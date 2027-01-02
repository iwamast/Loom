//! The whole window with keys and mouse, on projects made for the test. No real window, mouse or clipboard is involved.
use super::dialog::{Dialog, Link};
use super::sidebar::SideRow;
use super::*;
use loom_files::Choice;
use core::prelude::v1::test;
use std::fs;
use std::path::Path;
use std::time::Instant;

mod moved;
mod pack;
mod waiting;

const PREFIX: &str = "loom-ui-test-";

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
    // For threads other than this one, so that nothing ever gets to the user's own data.
    static DATA: std::sync::OnceLock<tempfile::TempDir> = std::sync::OnceLock::new();
    DATA.get_or_init(|| {
        let d = tempfile::Builder::new().prefix("loom-ui-data-").tempdir().unwrap();
        unsafe { std::env::set_var("LOOM_DATA_DIR", d.path()) };
        d
    });
    cx.executor().allow_parking();
    let dir = tempfile::Builder::new().prefix(PREFIX).tempdir().unwrap();
    // Each test has settings of its own: they run side by side.
    loom_catalog::use_data_dir(&dir.path().join("Data"));
    let root = PathBuf::from(dir.path().canonicalize().unwrap().to_string_lossy().trim_start_matches(r"\\?\")).join("Proj");
    for (i, f) in files.iter().enumerate() {
        put(&root.join(f), &format!("{i}"));
    }
    let at = root.clone();
    let (main, cx) = cx.add_window_view(move |w, cx| Main::new(Some(at), Layout::default(), Default::default(), w, cx));
    cx.update(|w, _| w.activate_window());
    let mut u = Ui { dir, root, main, cx };
    u.until("loaded", |m| m.loaded && m.indexed);
    u.main.update(u.cx, |m, cx| {
        // For every folder that nothing else is said about.
        m.folders.edit(|f| f.set_view(None, loom_catalog::View { view: Some(ViewMode::List), ..Default::default() })).unwrap();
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
    /// Also lets go of the key, which is when a focused button reacts.
    fn press(&mut self, k: &'static str) {
        self.keys(k);
        self.cx.simulate_event(KeyUpEvent { keystroke: Keystroke::parse(k).unwrap() });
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
    assert!(has(&v, "rename") && !has(&v, "tool:bru") && has(&v, "tag") && !has(&v, "to-copy") && !has(&v, "unpack") && !has(&v, "open-tab") && !has(&v, "edit"), "{v:?}");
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
    // The key opened it with the first one marked: the row of icons.
    u.keys("up");
    u.keys("down");
    u.keys("up");
    u.pick("zip");
    u.listed(&["D", "新しいフォルダー", "a.txt", "b.zip", "D.zip"]);
    // The project's own folder cannot be renamed or deleted, and an emptied menu can still be edited.
    u.main.update_in(u.cx, |m, w, cx| m.open_context(context::On::Tree, vec![String::new()], Point::default(), w, cx));
    let v = u.main.read_with(u.cx, |m, _| m.context_ids());
    assert!(!v.iter().any(|r| r.0 == "delete" || r.0 == "rename" || r.0 == "cut") && v.iter().any(|r| r.0 == "new-folder" || r.0 == "open"));
    u.keys("escape");
    u.main.update_in(u.cx, |m, w, cx| {
        *m.menu_set.set_mut(crate::menu::Scene::File) = Default::default();
        m.open_context(context::On::Items, vec!["a.txt".into()], Point::default(), w, cx);
    });
    assert_eq!(u.main.read_with(u.cx, |m, _| m.context_ids()), [("edit".to_string(), true)]);
    u.keys("down enter");
    assert!(u.main.read_with(u.cx, |m, _| m.setup_front() && m.setup.as_ref().is_some_and(|x| x.page == super::setup::Page::Menus && x.menus.scene == crate::menu::Scene::File)));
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

impl Ui<'_> {
    fn text(&mut self) -> String {
        self.main.read_with(self.cx, |m, cx| m.search.read(cx).text().to_string())
    }
    fn is_open(&mut self) -> bool {
        self.main.read_with(self.cx, |m, _| m.finder.open)
    }
    fn side(&mut self, row: SideRow) -> Point<Pixels> {
        self.main.read_with(self.cx, |m, _| m.side_list.bounds_for_item(m.side.iter().position(|r| *r == row).unwrap()).unwrap().center())
    }
    fn click(&mut self, at: Point<Pixels>, count: usize) {
        for n in 1..=count {
            self.cx.simulate_event(MouseDownEvent { position: at, button: MouseButton::Left, click_count: n, modifiers: Modifiers::default(), first_mouse: false });
            self.cx.simulate_event(MouseUpEvent { position: at, button: MouseButton::Left, click_count: n, modifiers: Modifiers::default() });
        }
        self.settle();
    }
    fn favorites(&mut self) -> Vec<String> {
        self.main.read_with(self.cx, |m, _| m.marks.favorites().iter().map(|f| f.label().to_string()).collect())
    }
}

#[gpui::test]
fn searching_in_three_places(cx: &mut TestAppContext) {
    let mut u = ui(cx, &["D/E/rock_1.png", "D/rock_2.fbx", "D/tree.hda", "rock_3.txt"]);
    assert!(!u.is_open());
    u.go("D");
    u.keys("ctrl-f");
    assert!(u.is_open());
    u.cx.simulate_input("rock");
    u.listed(&["D/rock_2.fbx"]);
    u.keys("ctrl-shift-f");
    u.listed(&["D/E/rock_1.png", "D/rock_2.fbx"]);
    u.keys("ctrl-k");
    assert_eq!(u.text(), "rock");
    u.listed(&["D/E/rock_1.png", "D/rock_2.fbx", "rock_3.txt"]);
    // The text was selected: typing replaces it. Escape empties it first, then leaves.
    u.cx.simulate_input("tree");
    u.listed(&["D/tree.hda"]);
    u.keys("escape");
    assert!(u.text().is_empty() && u.is_open());
    u.keys("escape");
    assert!(!u.is_open());
    // From other boxes and from an open menu.
    u.select(&["D/rock_2.fbx"]);
    u.keys("t ctrl-k");
    assert!(u.is_open());
    u.keys("escape shift-f10 ctrl-f");
    assert!(u.is_open() && u.main.read_with(u.cx, |m, _| m.context.is_none() && m.tabs.cur().p.scope() == Scope::Folder));
    // The other pane has its own place and text.
    u.cx.simulate_input("rock");
    u.keys("enter");
    assert!(!u.is_open());
    u.main.update(u.cx, |m, cx| m.split(false, cx));
    u.settle();
    u.keys("ctrl-k");
    assert_eq!(u.text(), "");
    u.main.update(u.cx, |m, cx| m.activate(0, cx));
    u.settle();
    assert_eq!((u.text().as_str(), u.main.read_with(u.cx, |m, _| m.tabs.cur().p.scope())), ("rock", Scope::Folder));
}

#[gpui::test]
fn search_panel_with_keyboard_and_mouse(cx: &mut TestAppContext) {
    let mut u = ui(cx, &["D/a.png", "D/b.fbx", "D/c.hda", "x.png"]);
    u.keys("ctrl-shift-f tab");
    let on_text = |u: &mut Ui| u.main.update_in(u.cx, |m, w, cx| m.search.read(cx).focus.is_focused(w));
    assert!(u.is_open() && !on_text(&mut u));
    // Down to the filters, open the first one, and choose meshes and then textures as well.
    u.keys("down down enter");
    u.listed(&["D/b.fbx"]);
    u.keys("down space");
    u.listed(&["D/a.png", "D/b.fbx", "x.png"]);
    assert_eq!(u.main.read_with(u.cx, |m, _| m.tabs.cur().asked.0), [1, 2, 1, 0, 0]);
    // Back up on the button, Delete takes the filter off.
    u.keys("up up delete");
    assert_eq!(u.main.read_with(u.cx, |m, _| m.tabs.cur().query.count()), 0);
    // Up again to the places; the whole way around leads back to the text.
    u.keys("up left enter");
    assert!(on_text(&mut u) && u.main.read_with(u.cx, |m, _| m.tabs.cur().p.scope()) == Scope::Folder);
    u.keys("shift-tab");
    assert!(!on_text(&mut u));
    u.keys("tab");
    assert!(on_text(&mut u));
    // A click in the panel leaves the keyboard with the text.
    u.cx.simulate_input("a.");
    let b = u.main.read_with(u.cx, |m, _| m.search_at.get());
    let below = point(b.center().x, b.bottom() + px(45.0 + 18.0));
    u.click(below, 1);
    assert!(on_text(&mut u) && u.is_open());
    assert_eq!(u.main.read_with(u.cx, |m, _| m.tabs.cur().p.scope()), Scope::Below);
    u.listed(&["D/a.png"]);
    // One next to it closes it and keeps the text.
    let away = u.main.read_with(u.cx, |m, _| m.pane_at[0].get().bottom_right() - point(px(20.0), px(20.0)));
    u.click(away, 1);
    assert!(!u.is_open() && !on_text(&mut u));
    assert_eq!(u.text(), "a.");
    u.click(b.center(), 1);
    assert!(u.is_open() && on_text(&mut u));
}

#[gpui::test]
fn favourites_with_mouse_and_keys(cx: &mut TestAppContext) {
    let fav = |r: &str| SideRow::Favorite(r.into());
    let mut u = ui(cx, &["A/a.txt", "B/b.txt", "C/c.txt", "file.txt"]);
    u.main.update(u.cx, |m, cx| m.toggle_favorite_of(&["A".into(), "B".into(), "C".into(), "file.txt".into()], cx));
    u.select(&["file.txt"]);
    let here = |u: &mut Ui| u.main.read_with(u.cx, |m, _| m.tabs.cur().p.folder.clone());
    // One click selects, two open.
    let at = u.side(fav("A"));
    u.click(at, 1);
    assert_eq!((here(&mut u).as_str(), u.main.read_with(u.cx, |m, _| m.side_at.clone())), ("", Some(fav("A"))));
    // Alt+arrows sort them, and do not leave the folder.
    u.keys("alt-down alt-down alt-up");
    assert_eq!(u.favorites(), ["B", "A", "C", "file.txt"]);
    u.keys("f2");
    u.cx.simulate_input("入口");
    u.keys("enter");
    assert_eq!(u.favorites(), ["B", "入口", "C", "file.txt"]);
    // Delete takes it out of the list and leaves files alone, also the one selected in the pane.
    u.keys("delete delete");
    assert_eq!(u.favorites(), ["B", "file.txt"]);
    assert!(u.root.join("A/a.txt").exists() && u.root.join("C/c.txt").exists() && u.root.join("file.txt").exists());
    u.keys("delete delete delete");
    assert!(u.favorites().is_empty() && u.main.read_with(u.cx, |m, _| !m.busy()) && u.root.join("file.txt").exists());
    // Dragged: before the first one, then behind the last.
    u.main.update(u.cx, |m, cx| m.toggle_favorite_of(&["A".into(), "B".into(), "C".into()], cx));
    u.settle();
    let (a, b, c) = (u.side(fav("A")), u.side(fav("B")), u.side(fav("C")));
    u.drag(c, a - point(px(0.0), px(6.0)), Modifiers::default());
    u.drop(a - point(px(0.0), px(6.0)));
    assert_eq!(u.favorites(), ["C", "A", "B"]);
    u.drag(b, c + point(px(0.0), px(60.0)), Modifiers::default());
    u.drop(c + point(px(0.0), px(60.0)));
    assert_eq!(u.favorites(), ["C", "B", "A"]);
    let at = u.side(fav("B"));
    u.click(at, 2);
    assert_eq!(here(&mut u), "B");
    // Enter does the same.
    u.click(at, 1);
    u.keys("up enter");
    assert_eq!(here(&mut u), "C");
    // One whose folder is gone stays, asks, and can be pointed elsewhere.
    fs::rename(u.root.join("B"), u.dir.path().join("B")).unwrap();
    u.until("gone", |m| !m.entries.contains_key("B"));
    assert_eq!(u.favorites(), ["C", "B", "A"]);
    let at = u.side(fav("B"));
    u.click(at, 2);
    assert!(u.main.read_with(u.cx, |m, _| matches!(m.dialogs.front(), Some(Dialog::Lost { path, .. }) if path == "B")));
    u.keys("escape");
    let (inside, outside) = (u.root.join("file.txt"), u.dir.path().join("B"));
    u.main.update(u.cx, |m, cx| m.repoint(Link::Favorite, "B", &outside, cx));
    assert!(u.main.read_with(u.cx, |m, _| m.error.is_some()));
    u.main.update(u.cx, |m, cx| m.repoint(Link::Favorite, "B", &inside, cx));
    u.settle();
    assert_eq!(u.favorites(), ["C", "file.txt", "A"]);
}

#[gpui::test]
fn renaming_tags(cx: &mut TestAppContext) {
    let mut u = ui(cx, &["a.txt", "b.txt", "c.txt"]);
    for (f, t) in [("a.txt", "rock"), ("b.txt", "rock"), ("b.txt", "岩"), ("c.txt", "岩")] {
        u.tag(f, t);
    }
    u.main.update(u.cx, |m, cx| m.marked(Ok(true), cx));
    u.settle();
    let at = u.side(SideRow::Tag("rock".into()));
    u.click(at, 1);
    u.listed(&["a.txt", "b.txt"]);
    // The filter keeps up with the name.
    u.keys("f2");
    u.cx.simulate_input("stone");
    u.keys("enter");
    u.listed(&["a.txt", "b.txt"]);
    assert_eq!(u.tags("a.txt"), ["stone"]);
    u.keys("f2");
    u.cx.simulate_input("x");
    u.keys("escape");
    assert_eq!(u.tags("a.txt"), ["stone"]);
    // Merged from the menu.
    let at = u.side(SideRow::Tag("stone".into()));
    assert_eq!(u.right_click(at), ["tag-filter", "tag-name"]);
    u.pick("tag-name");
    u.cx.simulate_input("岩");
    u.keys("enter");
    // Two become one only after a question.
    assert!(u.dialog_is(|d| matches!(d, Dialog::Merge { from, to, files: (2, 2) } if from == "stone" && to == "岩")));
    u.keys("escape");
    assert_eq!(u.tags("a.txt"), ["stone"]);
    u.right_click(at);
    u.pick("tag-name");
    u.cx.simulate_input("岩");
    u.keys("enter enter");
    u.listed(&["a.txt", "b.txt", "c.txt"]);
    assert_eq!(u.main.read_with(u.cx, |m, _| m.marks.all_tags().len()), 1);
    // In between a file operation: everything is undone in order.
    u.select(&["c.txt"]);
    u.main.update_in(u.cx, |m, w, cx| w.focus(&m.focus, cx));
    u.keys("delete");
    u.listed(&["a.txt", "b.txt"]);
    u.keys("ctrl-z");
    u.listed(&["a.txt", "b.txt", "c.txt"]);
    u.keys("ctrl-z");
    assert_eq!((u.tags("a.txt"), u.tags("b.txt"), u.tags("c.txt")), (vec!["stone".into()], vec!["stone".into(), "岩".into()], vec!["岩".into()]));
    u.keys("ctrl-z");
    assert_eq!(u.tags("a.txt"), ["rock"]);
    u.keys("ctrl-y ctrl-y");
    assert_eq!((u.tags("a.txt"), u.tags("b.txt")), (vec!["岩".to_string()], vec!["岩".to_string()]));
}

#[gpui::test]
fn paths_sorting_and_chips(cx: &mut TestAppContext) {
    let mut u = ui(cx, &["D/x.png", "a.png", "b.fbx"]);
    u.main.update_in(u.cx, |m, w, cx| m.open_context(context::On::Path, vec![], point(px(400.0), px(120.0)), w, cx));
    assert_eq!(u.main.read_with(u.cx, |m, _| m.context_ids().len()), 4);
    u.keys("down enter");
    assert!(u.main.read_with(u.cx, |m, _| m.prefs.full_paths && m.context.is_none()));
    // The heading of the list sorts by it, and the other way round when clicked again.
    let head = u.main.read_with(u.cx, |m, _| m.pane_at[0].get().origin) + point(px(40.0), px(17.0));
    u.click(head, 1);
    u.listed(&["D", "b.fbx", "a.png"]);
    u.click(head, 1);
    u.listed(&["D", "a.png", "b.fbx"]);
    // Counted where the filters look.
    u.main.update(u.cx, |m, cx| {
        m.tabs.cur_mut().filters_open = true;
        m.refilter(cx);
    });
    assert_eq!(u.main.read_with(u.cx, |m, _| m.tabs.cur().kinds), [1, 1, 0, 0, 0]);
    put(&u.root.join("new.hda"), "h");
    u.until("counted", |m| m.tabs.cur().kinds == [1, 1, 1, 0, 0]);
    // With sub-folders; where the search looks does not matter.
    u.main.update(u.cx, |m, cx| {
        m.tabs.cur_mut().p.set_scope(Scope::Folder);
        m.turn_below(cx);
    });
    assert_eq!(u.main.read_with(u.cx, |m, _| m.tabs.cur().kinds), [1, 2, 1, 0, 0]);
    u.main.update(u.cx, |m, _| m.tabs.cur_mut().p.set_scope(Scope::Project));
    u.go("D");
    assert_eq!(u.main.read_with(u.cx, |m, _| m.tabs.cur().kinds), [0, 1, 0, 0, 0]);
}

#[gpui::test]
fn search_and_filters_apart(cx: &mut TestAppContext) {
    let mut u = ui(cx, &["D/E/rock.png", "D/E/rock.fbx", "D/tree.png", "D/stone.fbx", "rock.png"]);
    u.go("D");
    let look = |u: &mut Ui| u.main.read_with(u.cx, |m, _| (m.tabs.cur().p.scope(), m.tabs.cur().p.below, m.tabs.cur().filter.kinds, m.tabs.cur().query.active()));
    u.main.update(u.cx, |m, cx| {
        m.tabs.cur_mut().filters_open = true;
        m.tabs.cur_mut().filter.kinds = 2;
        m.refilter(cx);
    });
    u.listed(&["D/tree.png"]);
    // The search does not care about the filters, and leaves them and where they look alone.
    u.keys("ctrl-shift-f");
    u.cx.simulate_input("rock");
    u.listed(&["D/E/rock.fbx", "D/E/rock.png"]);
    u.keys("ctrl-k");
    u.listed(&["D/E/rock.fbx", "D/E/rock.png", "rock.png"]);
    assert_eq!(look(&mut u), (Scope::Project, false, 2, true));
    // A condition of the panel counts as a search, also without a text.
    u.main.update(u.cx, |m, cx| {
        m.tabs.cur_mut().query.kinds = 1;
        m.refilter(cx);
    });
    u.listed(&["D/E/rock.fbx"]);
    u.keys("ctrl-k backspace");
    u.listed(&["D/E/rock.fbx", "D/stone.fbx"]);
    u.main.update(u.cx, |m, cx| m.stop_search(cx));
    u.listed(&["D/tree.png"]);
    assert_eq!(look(&mut u), (Scope::Project, false, 2, false));
    // Sub-folders for the filters only.
    u.main.update(u.cx, |m, cx| m.turn_below(cx));
    u.listed(&["D/E/rock.png", "D/tree.png"]);
    assert_eq!(look(&mut u), (Scope::Project, true, 2, false));
    // What is kept as a collection is what decides about the list.
    let rule = |u: &mut Ui| {
        u.main.update_in(u.cx, |m, w, cx| m.save_rule(w, cx));
        u.settle();
        u.main.read_with(u.cx, |m, _| {
            let r = m.colls.list.last().unwrap().rule.clone().unwrap();
            (r.dir.map(|d| d.path), r.deep, r.filter["kinds"].as_u64().unwrap(), r.filter["text"].as_str().unwrap().to_string())
        })
    };
    assert_eq!(rule(&mut u), (Some("D".into()), true, 2, "".into()));
    u.keys("escape ctrl-k");
    u.cx.simulate_input("tree");
    u.settle();
    assert_eq!(rule(&mut u), (None, false, 0, "tree".into()));
    // An old file knows nothing of it: only the folder.
    assert!(!serde_json::from_str::<loom_catalog::PanePref>(r#"{"deep":true}"#).unwrap().below);
}

impl Ui<'_> {
    fn on_shelf(&mut self) -> Vec<Vec<String>> {
        self.main.read_with(self.cx, |m, _| m.shelves.tabs.iter().map(|t| t.items.iter().map(|i| i.label().to_string()).collect()).collect())
    }
    /// Middle of an item of the shelf.
    fn shelved(&mut self, i: usize) -> Point<Pixels> {
        // Head and tabs, then 66 wide with a gap of 4.
        let left = self.main.read_with(self.cx, |m, _| m.shelf_left());
        point(left + px(8.0 + 33.0 + 70.0 * i as f32), px(40.0 + 4.0 + 27.0 + 27.0))
    }
    fn note(&mut self) -> String {
        self.main.read_with(self.cx, |m, _| m.note.clone().unwrap_or_default())
    }
    fn folder(&mut self) -> String {
        self.main.read_with(self.cx, |m, _| m.tabs.cur().p.folder.clone())
    }
    fn menu(&mut self) -> Vec<(String, bool)> {
        self.main.read_with(self.cx, |m, _| m.context_ids())
    }
    /// Chooses from the open menu with the keyboard.
    fn pick(&mut self, id: &str) {
        let v = self.menu();
        let n = v.iter().filter(|r| r.0 != "-" && r.1).position(|r| r.0 == id).unwrap_or_else(|| panic!("no {id} in {v:?}"));
        // From the beginning; the row of icons is one step.
        let icons = self.main.update(self.cx, |m, _| m.context_icons());
        let steps = if n < icons { "down ".to_string() + &"right ".repeat(n) } else { "down ".repeat(n + 1 - icons.saturating_sub(1)) };
        self.keys(steps.trim_end());
        self.keys("enter");
    }
    fn menu_on(&mut self, on: context::On, rels: &[&str]) {
        let v = rels.iter().map(|r| r.to_string()).collect();
        self.main.update_in(self.cx, |m, w, cx| m.open_context(on, v, point(px(300.0), px(200.0)), w, cx));
        self.settle();
    }
    fn dialog_is(&mut self, f: impl Fn(&Dialog) -> bool) -> bool {
        self.main.read_with(self.cx, |m, _| m.dialogs.front().is_some_and(f))
    }
}

fn plain() -> Modifiers {
    Modifiers::default()
}

#[gpui::test]
fn the_shelf(cx: &mut TestAppContext) {
    let mut u = ui(cx, &["A/a.txt", "B/b.txt", "c.txt", "d.txt"]);
    assert!(u.on_shelf().is_empty());
    // From the menu, then dragged to its front.
    u.menu_on(context::On::Items, &["A", "c.txt"]);
    u.pick("shelf");
    assert_eq!(u.on_shelf(), [["A", "c.txt"]]);
    let (from, to) = (u.row(0, "d.txt"), u.shelved(0) - point(px(20.0), px(0.0)));
    u.drag(from, to, plain());
    u.drop(to);
    assert_eq!(u.on_shelf(), [["d.txt", "A", "c.txt"]]);
    assert!(u.root.join("d.txt").exists() && u.main.read_with(u.cx, |m, _| !m.busy()));
    // Sorted with the mouse and with keys; one click only selects.
    let (from, to) = (u.shelved(0), u.shelved(2) + point(px(25.0), px(0.0)));
    u.drag(from, to, plain());
    u.drop(to);
    assert_eq!(u.on_shelf(), [["A", "c.txt", "d.txt"]]);
    let at = u.shelved(0);
    u.click(at, 1);
    assert_eq!(u.folder(), "");
    u.keys("alt-right right alt-left");
    assert_eq!(u.on_shelf(), [["c.txt", "d.txt", "A"]]);
    // A name of its own, which leaves the file alone.
    u.keys("f2");
    u.cx.simulate_input("メモ");
    u.keys("enter");
    assert_eq!(u.on_shelf(), [["c.txt", "メモ", "A"]]);
    // Taken off, and put back where it was. The keyboard goes on from the shelf.
    u.keys("delete");
    assert_eq!(u.on_shelf(), [["c.txt", "A"]]);
    assert!(u.root.join("d.txt").exists());
    u.keys("ctrl-z");
    assert_eq!(u.on_shelf(), [["c.txt", "メモ", "A"]]);
    u.keys("ctrl-y ctrl-z");
    assert_eq!(u.on_shelf(), [["c.txt", "メモ", "A"]]);
    // It keeps up with files that are renamed and moved here.
    u.select(&["A"]);
    u.main.update_in(u.cx, |m, w, cx| w.focus(&m.focus, cx));
    u.keys("f2");
    u.cx.simulate_input("Z");
    u.keys("enter");
    u.listed(&["B", "Z", "c.txt", "d.txt"]);
    assert_eq!(u.on_shelf(), [["c.txt", "メモ", "Z"]]);
    let at = u.shelved(2);
    u.click(at, 2);
    assert_eq!(u.folder(), "Z");
    // A file is opened, and the list stays where it is.
    let at = u.shelved(0);
    u.click(at, 2);
    assert_eq!((u.folder().as_str(), u.main.read_with(u.cx, |m, _| m.launched.len())), ("Z", 1));
    u.go("");
    // Not onto folders: these are only short cuts.
    let (from, to) = (u.shelved(0), u.row(0, "B"));
    u.drag(from, to, plain());
    u.drop(to);
    assert!(u.note().contains("ショートカット") && u.root.join("c.txt").exists());
    // Files onto a folder of the shelf do move.
    let (from, to) = (u.row(0, "d.txt"), u.shelved(2));
    u.drag(from, to, plain());
    u.drop(to);
    u.until("moved", |m| !m.busy() && m.entries.contains_key("Z/d.txt"));
    assert_eq!(u.on_shelf(), [["c.txt", "メモ", "Z"]]);
}

#[gpui::test]
fn tabs_of_the_shelf(cx: &mut TestAppContext) {
    let mut u = ui(cx, &["A/a.txt", "B/b.txt"]);
    u.menu_on(context::On::Items, &["A", "B"]);
    u.pick("shelf");
    u.menu_on(context::On::ShelfAdd, &[]);
    u.pick("shelf-new");
    u.cx.simulate_input("岩場");
    u.keys("enter");
    let names = |u: &mut Ui| u.main.read_with(u.cx, |m, _| m.shelves.tabs.iter().map(|t| t.name.clone()).collect::<Vec<_>>());
    let n = names(&mut u);
    assert_eq!((n.len(), n[1].as_str()), (2, "岩場"));
    // An item from one tab to the other.
    let ids = u.main.read_with(u.cx, |m, _| m.shelves.tabs.iter().map(|t| t.id).collect::<Vec<_>>());
    let tab = |u: &mut Ui, i: usize| u.main.read_with(u.cx, |m, _| m.shelf_tab_at(i));
    let at = tab(&mut u, 0);
    u.click(at, 1);
    assert_eq!(u.main.read_with(u.cx, |m, _| m.shelf_tab()), Some(ids[0]));
    let (from, to) = (u.shelved(0), tab(&mut u, 1));
    u.drag(from, to, plain());
    u.drop(to);
    assert_eq!(u.on_shelf(), [["B"], ["A"]]);
    // Tabs with the mouse and with keys.
    let (from, to) = (tab(&mut u, 0), tab(&mut u, 1) + point(px(15.0), px(0.0)));
    u.drag(from, to, plain());
    u.drop(to);
    let order = |u: &mut Ui| u.main.read_with(u.cx, |m, _| m.open_shelves(0));
    assert_eq!(order(&mut u), [ids[1], ids[0]]);
    u.keys("alt-left");
    assert_eq!((order(&mut u), u.on_shelf()), (ids.clone(), vec![vec!["B".to_string()], vec!["A".into()]]));
    // Taken away only by the menu; that asks, and it comes back with all of it, where it was.
    u.keys("delete");
    assert!(u.dialog_is(|_| true) == false && u.note().contains("削除"));
    u.menu_on(context::On::ShelfTab, &[&ids[0].to_string()]);
    u.pick("drop");
    assert!(u.dialog_is(|d| matches!(d, Dialog::DropShelf { .. })));
    u.keys("enter");
    assert_eq!((u.on_shelf(), order(&mut u)), (vec![vec!["A".to_string()]], vec![ids[1]]));
    u.keys("ctrl-z");
    assert_eq!((u.on_shelf(), order(&mut u)), (vec![vec!["B".to_string()], vec!["A".into()]], ids.clone()));
    // Folded away it needs less room, and the keyboard finds it from the files and back.
    let h = u.main.read_with(u.cx, |m, _| m.shelf_h());
    u.click(point(px(30.0), px(58.0)), 1);
    assert!(u.main.read_with(u.cx, |m, _| m.shelf_h()) < h);
    u.main.update_in(u.cx, |m, w, cx| w.focus(&m.focus, cx));
    u.keys("shift-tab");
    assert!(u.main.update_in(u.cx, |m, w, _| m.shelf.focus.is_focused(w)));
    u.keys("shift-tab");
    assert!(u.main.update_in(u.cx, |m, w, _| m.side_focus.is_focused(w)));
    u.keys("tab tab");
    assert!(u.main.update_in(u.cx, |m, w, _| m.focus.is_focused(w)));
    // What is gone stays, and asks.
    u.main.update(u.cx, |m, _| m.layout.shelf_open = true);
    fs::rename(u.root.join("B"), u.dir.path().join("B")).unwrap();
    u.until("gone", |m| !m.entries.contains_key("B"));
    let at = u.main.read_with(u.cx, |m, _| m.shelves.tabs[0].id);
    u.main.update_in(u.cx, |m, w, cx| m.open_shelved(at, "B".into(), w, cx));
    assert!(u.dialog_is(|d| matches!(d, Dialog::Lost { link: Link::Shelf(_), .. })));
}

#[gpui::test]
fn the_shelf_in_parts(cx: &mut TestAppContext) {
    let mut u = ui(cx, &["A/a.txt", "B/b.txt", "C/c.txt", "D/d.txt"]);
    // What the version before has written: all of it is open in one part.
    u.main.update(u.cx, |m, cx| {
        for (n, v) in [("い", ["A", "B"]), ("ろ", ["C", "D"])] {
            let places: Vec<_> = v.iter().map(|r| loom_catalog::Place::of(&m.entries[*r])).collect();
            m.shelves.edit(|s| {
                let id = s.add_tab();
                s.rename_tab(id, n);
                s.add(id, 0, &places)
            }).unwrap();
        }
        (m.prefs.shelves, m.prefs.shelf) = (vec![], m.shelves.tabs[1].id);
        m.load_splits();
        cx.notify();
    });
    u.settle();
    let ids = u.main.read_with(u.cx, |m, _| m.shelves.tabs.iter().map(|t| t.id).collect::<Vec<_>>());
    let (a, b) = (ids[0], ids[1]);
    let state = |u: &mut Ui| u.main.read_with(u.cx, |m, _| ((0..m.parts()).map(|p| (m.open_shelves(p), m.shown_shelf(p))).collect::<Vec<_>>(), m.part()));
    assert_eq!(state(&mut u), (vec![(vec![a, b], Some(b))], 0));
    let ab = [vec!["A".to_string(), "B".into()], vec!["C".into(), "D".into()]];
    assert_eq!(u.on_shelf(), ab);
    // To the right with the one that is shown; its things stay as they are.
    u.menu_on(context::On::ShelfPart, &[]);
    u.pick("shelf-split");
    assert_eq!(state(&mut u), (vec![(vec![a], Some(a)), (vec![b], Some(b))], 1));
    // With only one there, the new part is empty.
    u.menu_on(context::On::ShelfPart, &[]);
    u.pick("shelf-split");
    assert_eq!(state(&mut u), (vec![(vec![a], Some(a)), (vec![b], Some(b)), (vec![], None)], 2));
    u.menu_on(context::On::ShelfPart, &[]);
    assert!(u.menu().contains(&("shelf-split".into(), false)));
    u.keys("escape");
    // The list of saved ones stays open while they are switched on and off, and says where else they are.
    u.menu_on(context::On::Saved, &[]);
    u.keys("down enter");
    assert_eq!(state(&mut u).0[2], (vec![a], Some(a)));
    assert_eq!(u.main.read_with(u.cx, |m, _| (m.also_open(2, a), m.also_open(1, a))), ("（左でも表示中）".into(), "（左・右でも表示中）".into()));
    u.keys("down enter enter enter");
    assert_eq!(state(&mut u).0[2], (vec![a, b], Some(b)));
    u.keys("escape");
    // One shelf in two parts: dragging from one to the other only puts it in order.
    let item = |u: &mut Ui, p: usize, i: usize| u.main.read_with(u.cx, |m, _| point(m.shelf_left_of(p) + px(8.0 + 33.0 + 70.0 * i as f32), px(98.0)));
    let (from, to) = (item(&mut u, 1, 0), item(&mut u, 2, 1) + point(px(25.0), px(0.0)));
    u.drag(from, to, plain());
    u.drop(to);
    assert_eq!(u.on_shelf()[1], ["D", "C"]);
    // Between two shelves it moves.
    let (from, to) = (item(&mut u, 0, 0), item(&mut u, 1, 0) - point(px(25.0), px(0.0)));
    u.drag(from, to, plain());
    u.drop(to);
    assert_eq!(u.on_shelf(), [vec!["B".to_string()], vec!["A".into(), "D".into(), "C".into()]]);
    // A tab onto a part that has it: it is shown there, and not twice.
    let (from, to) = u.main.read_with(u.cx, |m, _| (m.shelf_tab_in(1, 0), m.shelf_tab_in(2, 0)));
    u.drag(from, to, plain());
    assert_eq!(state(&mut u).0[1].0, [b]);
    u.drop(to);
    assert_eq!(state(&mut u), (vec![(vec![a], Some(a)), (vec![], None), (vec![a, b], Some(b))], 2));
    // Given up with Esc.
    let (from, to) = u.main.read_with(u.cx, |m, _| (m.shelf_tab_in(2, 0), m.part_place(1).center()));
    u.drag(from, to, plain());
    u.keys("escape");
    u.drop(to);
    assert_eq!(state(&mut u).0[2].0, [a, b]);
    // Onto the empty part, which stays when it is left again.
    u.drag(from, to, plain());
    u.drop(to);
    assert_eq!(state(&mut u), (vec![(vec![a], Some(a)), (vec![a], Some(a)), (vec![b], Some(b))], 1));
    u.main.update(u.cx, |m, cx| m.close_shelf(1, a, cx));
    u.settle();
    assert_eq!((state(&mut u).0[1].clone(), u.on_shelf().len()), ((vec![], None), 2));
    // Something for the shelf goes to what the part used last shows; that one is empty, so to the first that is not.
    u.main.update(u.cx, |m, cx| m.add_to_shelf(&["D".into()], None, usize::MAX, cx));
    assert_eq!(u.on_shelf()[0], ["B", "D"]);
    // Dropped on an empty part it gets a shelf of its own.
    let (from, to) = (u.row(0, "C"), u.main.read_with(u.cx, |m, _| m.part_place(1).center() + point(px(0.0), px(14.0))));
    u.drag(from, to, plain());
    u.drop(to);
    let v = u.on_shelf();
    assert_eq!((v.len(), v[2].as_slice()), (3, ["C".to_string()].as_slice()));
    let c = state(&mut u).0[1].1.unwrap();
    // The edge: with the mouse, a double click, and the arrow keys. The third part keeps its width.
    let wide = |u: &mut Ui| u.main.read_with(u.cx, |m, _| [0, 1, 2].map(|p| f32::from(m.part_place(p).size.width).round()));
    // Give or take one for whole pixels.
    let near = |a: [f32; 3], b: [f32; 3]| assert!(a.iter().zip(b).all(|(a, b)| (a - b).abs() <= 1.0), "{a:?} {b:?}");
    let w = wide(&mut u);
    let at = u.main.read_with(u.cx, |m, _| point(m.part_place(0).right() + px(4.0), px(70.0)));
    u.drag(at, at + point(px(60.0), px(0.0)), plain());
    u.drop(at + point(px(60.0), px(0.0)));
    near(wide(&mut u), [w[0] + 60.0, w[1] - 60.0, w[2]]);
    u.keys("left");
    near(wide(&mut u), [w[0] + 44.0, w[1] - 44.0, w[2]]);
    u.drag(at + point(px(44.0), px(0.0)), at - point(px(2000.0), px(0.0)), plain());
    u.drop(at);
    assert_eq!(wide(&mut u)[0], 180.0);
    let at = u.main.read_with(u.cx, |m, _| point(m.part_place(0).right() + px(4.0), px(70.0)));
    let shares = |u: &mut Ui| u.main.read_with(u.cx, |m, _| m.prefs.shelves.iter().map(|p| p.share).collect::<Vec<_>>());
    // A narrow window changes no share.
    let kept = shares(&mut u);
    u.cx.simulate_resize(size(px(600.0), px(480.0)));
    u.settle();
    assert!(wide(&mut u).iter().all(|w| *w >= 180.0));
    assert_eq!(shares(&mut u), kept);
    u.cx.simulate_resize(size(px(1440.0), px(900.0)));
    u.settle();
    assert_eq!(wide(&mut u)[0], 180.0);
    u.click(at, 2);
    let w = wide(&mut u);
    assert!((w[0] - w[1]).abs() <= 1.0, "{w:?}");
    // Written down, and read again.
    u.main.update(u.cx, |m, _| m.save_prefs());
    let saved = u.main.read_with(u.cx, |m, _| (m.open.as_ref().unwrap().project.load_prefs().shelves, m.prefs.shelves.clone()));
    assert_eq!(saved.0, saved.1);
    // Taken away everywhere at once, and brought back where it was.
    u.main.update(u.cx, |m, _| m.open_in(0, c));
    let before = state(&mut u);
    u.menu_on(context::On::ShelfTab, &[&c.to_string()]);
    u.pick("drop");
    u.keys("enter");
    assert_eq!((state(&mut u).0[0].clone(), state(&mut u).0[1].clone(), u.on_shelf().len()), ((vec![a], Some(a)), (vec![], None), 2));
    u.keys("ctrl-z");
    assert_eq!((state(&mut u).0, u.on_shelf().len()), (before.0, 3));
    // The keyboard goes through all of it: tab, "+", next part.
    u.main.update_in(u.cx, |m, w, cx| {
        m.use_part(0);
        m.shelf.at = Some(SideRow::ShelfTab(c));
        w.focus(&m.shelf.focus, cx);
    });
    u.keys("right right");
    assert_eq!(state(&mut u).1, 1);
    u.keys("alt-right");
    assert_eq!(state(&mut u).0[1..], [(vec![], None), (vec![c, b], Some(c))]);
    // Without the part its shelves are still saved.
    for _ in 0..3 {
        u.main.update(u.cx, |m, cx| m.unsplit_shelf(cx));
    }
    assert_eq!((state(&mut u).0.len(), u.on_shelf().len()), (1, 3));
}

#[gpui::test]
fn the_middle_button(cx: &mut TestAppContext) {
    let mut u = ui(cx, &["A/B/a.txt", "C/c.txt", "d.txt"]);
    let click = |u: &mut Ui, at: Point<Pixels>, by: f32| {
        u.cx.simulate_mouse_down(at, MouseButton::Middle, Modifiers::default());
        u.cx.simulate_mouse_move(at + point(px(by), px(0.0)), MouseButton::Middle, Modifiers::default());
        u.cx.simulate_mouse_up(at + point(px(by), px(0.0)), MouseButton::Middle, Modifiers::default());
        u.settle();
    };
    let tabs = |u: &mut Ui| u.main.read_with(u.cx, |m, _| (m.tabs.list.iter().map(|t| t.panes[0].p.folder.clone()).collect::<Vec<_>>(), m.tabs.at));
    // Behind the current tab, which stays; nothing for a file, or when the mouse was moved.
    let at = u.row(0, "A");
    click(&mut u, at, 0.0);
    assert_eq!(tabs(&mut u), (vec!["".into(), "A".into()], 0));
    click(&mut u, at, 30.0);
    let at = u.row(0, "d.txt");
    click(&mut u, at, 0.0);
    assert_eq!(tabs(&mut u).0.len(), 2);
    // The tree, a favourite, the shelf and the path.
    let at = u.side(SideRow::Folder("C".into()));
    click(&mut u, at, 0.0);
    assert_eq!(tabs(&mut u), (vec!["".into(), "C".into(), "A".into()], 0));
    u.main.update(u.cx, |m, cx| {
        let e = m.entries["A/B"].clone();
        let r = m.marks.set_favorite(&[e], true);
        m.marked(r, cx);
        m.add_to_shelf(&["C".into()], None, usize::MAX, cx);
    });
    u.settle();
    let at = u.side(SideRow::Favorite("A/B".into()));
    click(&mut u, at, 0.0);
    let at = u.main.read_with(u.cx, |m, _| point(m.shelf_left() + px(40.0), px(98.0)));
    click(&mut u, at, 0.0);
    assert_eq!(tabs(&mut u), (vec!["".into(), "C".into(), "A/B".into(), "C".into(), "A".into()], 0));
    // On a tab it closes that one.
    let at = u.main.read_with(u.cx, |m, _| m.tab_place(1));
    click(&mut u, at, 0.0);
    assert_eq!(tabs(&mut u), (vec!["".into(), "A/B".into(), "C".into(), "A".into()], 0));
}

#[gpui::test]
fn tabs_become_panes(cx: &mut TestAppContext) {
    let mut u = ui(cx, &["A/a.txt", "A/b.txt", "B/c.txt"]);
    let state = |u: &mut Ui| u.main.read_with(u.cx, |m, _| (m.tabs.list.iter().map(|t| t.panes.iter().map(|v| v.p.folder.clone()).collect::<Vec<_>>().join("|")).collect::<Vec<_>>(), m.tabs.at, m.tabs.tab().at, m.tabs.tab().vertical));
    let is = |v: &[&str], at: usize, pane: usize, vertical: bool| (v.iter().map(|x| x.to_string()).collect::<Vec<_>>(), at, pane, vertical);
    // Three tabs; the one of A with something selected and a history.
    u.go("A");
    u.main.update(u.cx, |m, cx| {
        m.tabs.cur_mut().selected = ["A/b.txt".to_string()].into();
        m.open_tab("B".into(), cx);
        m.open_tab("".into(), cx);
    });
    u.settle();
    let tab = |u: &mut Ui, i: usize| u.main.read_with(u.cx, |m, _| m.tab_place(i));
    let pane = |u: &mut Ui, x: f32, y: f32| u.main.read_with(u.cx, |m, _| { let b = m.panes_at.get(); b.origin + point(b.size.width * x, b.size.height * y) });
    assert_eq!(state(&mut u), is(&["A", "B", ""], 2, 0, false));
    // Pressing alone changes nothing; a click brings it to the front.
    let at = tab(&mut u, 0);
    u.cx.simulate_mouse_down(at, MouseButton::Left, Modifiers::default());
    u.settle();
    assert_eq!(state(&mut u).1, 2);
    u.drop(at);
    assert_eq!(state(&mut u).1, 0);
    let at = tab(&mut u, 2);
    u.click(at, 1);
    // Among the tabs it only changes places, and the current one stays in front.
    let (from, to) = (tab(&mut u, 0), tab(&mut u, 1) + point(px(40.0), px(0.0)));
    u.drag(from, to, plain());
    u.drop(to);
    assert_eq!(state(&mut u), is(&["B", "A", ""], 2, 0, false));
    // Esc: everything as it was.
    let (from, to) = (tab(&mut u, 1), pane(&mut u, 0.1, 0.5));
    let before = tab(&mut u, 0);
    u.drag(from, before - point(px(40.0), px(0.0)), plain());
    assert_eq!(state(&mut u).0, ["A", "B", ""]);
    u.cx.simulate_mouse_move(to, MouseButton::Left, plain());
    u.keys("escape");
    u.drop(to);
    assert_eq!(state(&mut u), is(&["B", "A", ""], 2, 0, false));
    // The current tab itself goes nowhere.
    let (from, to) = (tab(&mut u, 2), pane(&mut u, 0.9, 0.5));
    u.drag(from, to, plain());
    u.drop(to);
    assert_eq!(state(&mut u), is(&["B", "A", ""], 2, 0, false));
    // To the left, with what was selected there.
    let (from, to) = (tab(&mut u, 1), pane(&mut u, 0.1, 0.5));
    u.drag(from, to, plain());
    u.drop(to);
    assert_eq!(state(&mut u), is(&["B", "A|"], 1, 0, false));
    assert_eq!(u.main.read_with(u.cx, |m, _| (m.tabs.cur().selected.iter().cloned().collect::<Vec<_>>(), m.tabs.cur().items.len(), m.can_travel(0, true))), (vec!["A/b.txt".to_string()], 2, true));
    // Not into two panes, and not two of them into one.
    let (from, to) = (tab(&mut u, 0), pane(&mut u, 0.9, 0.5));
    u.drag(from, to, plain());
    u.drop(to);
    assert_eq!(state(&mut u), is(&["B", "A|"], 1, 0, false));
    let at = tab(&mut u, 0);
    u.click(at, 1);
    let (from, to) = (tab(&mut u, 1), pane(&mut u, 0.9, 0.5));
    u.drag(from, to, plain());
    u.drop(to);
    assert_eq!(state(&mut u), is(&["B", "A|"], 0, 0, false));
    // Below.
    u.main.update(u.cx, |m, cx| m.open_tab("A".into(), cx));
    u.settle();
    let (from, to) = (tab(&mut u, 0), pane(&mut u, 0.5, 0.9));
    u.drag(from, to, plain());
    u.drop(to);
    assert_eq!(state(&mut u), is(&["A|B", "A|"], 0, 1, true));
    // And back: the first stays, the second is right of it, and what was worked in stays in front, with all it had.
    u.main.update(u.cx, |m, cx| {
        m.tabs.cur_mut().selected = ["B/c.txt".to_string()].into();
        m.apart(m.tabs.tab().id, cx);
    });
    u.settle();
    assert_eq!(state(&mut u), is(&["A", "B", "A|"], 1, 0, false));
    assert_eq!(u.main.read_with(u.cx, |m, _| (m.tabs.cur().selected.len(), m.tabs.cur().items.len())), (1, 1));
    // By a right click, on a tab behind; a tab of one pane has no such entry.
    let at = tab(&mut u, 2);
    let ids = u.right_click(at);
    assert_eq!(ids, ["tab-pin", "tab-save", "apart", "-", "tab-close"]);
    u.pick("apart");
    u.settle();
    assert_eq!(state(&mut u), is(&["A", "B", "A", ""], 1, 0, false));
    // The empty part of the path, dragged to the tabs. Elsewhere, or with Esc, nothing happens.
    u.keys("ctrl-shift-h");
    let path = u.main.read_with(u.cx, |m, _| { let b = m.pane_at[1].get(); point(b.left() + px(200.0), b.top() - px(18.0)) });
    let strip = tab(&mut u, 0);
    for (to, esc) in [(path + point(px(0.0), px(200.0)), false), (strip, true)] {
        u.drag(path, to, plain());
        if esc {
            u.keys("escape");
        }
        u.drop(to);
        assert_eq!(state(&mut u).0, ["A", "B|B", "A", ""]);
    }
    u.drag(path, strip, plain());
    assert!(u.main.read_with(u.cx, |m, _| m.tab_held.is_some()));
    u.drop(strip);
    assert_eq!(state(&mut u), is(&["A", "B", "B", "A", ""], 2, 0, false));
}

#[gpui::test]
fn the_shelf_makes_way_for_rows(cx: &mut TestAppContext) {
    let mut u = ui(cx, &["A/a.txt", "b.txt"]);
    u.main.update(u.cx, |m, cx| m.add_to_shelf(&["A".into()], None, usize::MAX, cx));
    let high = |u: &mut Ui, h: f32| {
        u.cx.simulate_resize(size(px(1200.0), px(h)));
        for _ in 0..3 {
            u.main.update(u.cx, |_, cx| cx.notify());
            u.settle();
        }
        // What is seen, and what the user chose.
        u.main.read_with(u.cx, |m, _| (m.shelf_open(), m.layout.shelf_open))
    };
    let turn = |u: &mut Ui| {
        u.main.update(u.cx, |m, cx| {
            m.turn_shelf_panel();
            cx.notify();
        });
        u.settle();
    };
    assert_eq!([high(&mut u, 800.0), high(&mut u, 300.0), high(&mut u, 800.0), high(&mut u, 300.0)], [(true, true), (false, true), (true, true), (false, true)]);
    // Opened by hand it stays open until the height changes.
    turn(&mut u);
    assert_eq!(high(&mut u, 300.0), (true, true));
    assert_eq!([high(&mut u, 301.0), high(&mut u, 800.0)], [(false, true), (true, true)]);
    // The limit: once folded, a few pixels more do not bring it back.
    let limit = (300..800).rev().step_by(4).find(|h| !high(&mut u, *h as f32).0).unwrap() as f32;
    assert_eq!([high(&mut u, limit + 4.0).0, high(&mut u, limit).0, high(&mut u, limit + 20.0).0, high(&mut u, limit + 6.0).0], [false, false, true, true]);
    // Two panes one above the other need more.
    assert!(high(&mut u, limit + 60.0).0);
    u.keys("ctrl-shift-j");
    assert!(!high(&mut u, limit + 60.0).0);
    u.keys("ctrl-shift-w");
    assert!(high(&mut u, limit + 60.0).0);
    // Folded by hand it stays so.
    turn(&mut u);
    assert_eq!([high(&mut u, 800.0), high(&mut u, 300.0), high(&mut u, 800.0)], [(false, false); 3]);
}

#[gpui::test]
fn what_is_in_front_glides(cx: &mut TestAppContext) {
    let mut u = ui(cx, &["A/a.txt", "B/b.txt"]);
    crate::win::EFFECTS.set(true);
    let at = |u: &mut Ui, key: &str| u.main.read_with(u.cx, |m, _| m.slides.drawn(key));
    let place = |u: &mut Ui, key: &str| u.main.read_with(u.cx, |m, _| m.slides.place(key)).map(|b| b.origin);
    let rest = |u: &mut Ui| {
        std::thread::sleep(Duration::from_millis(160));
        u.main.update(u.cx, |_, cx| cx.notify());
        u.settle();
    };
    rest(&mut u);
    let first = place(&mut u, tabs::FRONT).unwrap();
    // To the tab of the settings, and back when that is closed: it shrinks away.
    u.keys("ctrl-,");
    let own = place(&mut u, tabs::SETUP).unwrap();
    assert_eq!(place(&mut u, tabs::FRONT), Some(own));
    assert!(own.x > first.x);
    rest(&mut u);
    assert_eq!(at(&mut u, tabs::FRONT), Some(own));
    u.main.update(u.cx, |m, cx| m.close_setup(cx));
    assert!(u.main.read_with(u.cx, |m, _| m.tab_gone.is_some()));
    u.settle();
    assert_eq!(place(&mut u, tabs::FRONT), Some(first));
    rest(&mut u);
    assert_eq!((at(&mut u, tabs::FRONT), u.main.read_with(u.cx, |m, _| m.tab_gone.is_some())), (Some(first), false));
    // Where the tabs get another width, none is over another on the way.
    let wide = |u: &mut Ui| u.main.read_with(u.cx, |m, _| m.tab_bounds(0).unwrap().size.width);
    let (full, mut opened) = (wide(&mut u), 0);
    while wide(&mut u) > full * 0.95 {
        opened += 1;
        assert!(opened < 30);
        u.main.update(u.cx, |m, cx| m.open_tab("B".into(), cx));
        u.settle();
    }
    rest(&mut u);
    let squeezed = wide(&mut u);
    u.main.update(u.cx, |m, cx| m.close_one(m.tabs.list[1].id, cx));
    u.settle();
    assert!(wide(&mut u) > squeezed);
    let keys: Vec<_> = u.main.read_with(u.cx, |m, _| m.tabs.list.iter().map(|t| tabs::tab_key(t.id)).chain(["add-tab".to_string()]).collect());
    for k in &keys {
        assert_eq!(at(&mut u, k), place(&mut u, k), "{k}");
    }
    // Another shelf comes from the side of its tab.
    let ids = u.main.update(u.cx, |m, cx| {
        let v: Vec<u64> = m.shelves.edit(|s| Some(vec![s.add_tab(), s.add_tab()])).unwrap().unwrap();
        v.iter().for_each(|t| m.open_in(0, *t));
        cx.notify();
        v
    });
    rest(&mut u);
    let came = |u: &mut Ui, t: u64| {
        u.main.update(u.cx, |m, cx| {
            m.open_in(0, t);
            cx.notify();
            m.shelf.came[0].map(|c| c.1)
        })
    };
    assert_eq!((came(&mut u, ids[0]), came(&mut u, ids[1])), (Some(-1.0), Some(1.0)));
    rest(&mut u);
    assert_eq!(came(&mut u, ids[1]), None);
    let key = format!("shelf 0 {}", ids[1]);
    assert_eq!(place(&mut u, "shelf-front 0"), place(&mut u, &key));
}

#[gpui::test]
fn things_make_room(cx: &mut TestAppContext) {
    let mut u = ui(cx, &["A/a.txt", "B/b.txt", "C/c.txt", "d.txt"]);
    crate::win::EFFECTS.set(true);
    let drawn = |u: &mut Ui, key: &str| u.main.read_with(u.cx, |m, _| m.slides.drawn(key).unwrap());
    let rest = |u: &mut Ui| {
        std::thread::sleep(Duration::from_millis(160));
        u.main.update(u.cx, |_, cx| cx.notify());
        u.settle();
    };
    let near = |a: Point<Pixels>, b: Point<Pixels>| assert!((a.x - b.x).abs() < px(1.5) && (a.y - b.y).abs() < px(1.5), "{a:?} {b:?}");
    // Heads: the one between moves by the width of the dragged one, and is just there when that is let go.
    let head = |u: &mut Ui, id: &str| u.main.read_with(u.cx, |m, _| m.head_places(0).into_iter().find(|h| h.0 == id).unwrap().1);
    let (time, size) = (head(&mut u, "time"), head(&mut u, "size"));
    u.drag(size.center(), time.origin + point(px(3.0), px(8.0)), plain());
    assert_eq!(head(&mut u, "time"), time);
    rest(&mut u);
    let aside = time.origin + point(size.size.width + px(16.0), px(0.0));
    near(drawn(&mut u, "head 0 time"), aside);
    u.drop(time.origin + point(px(3.0), px(8.0)));
    near(drawn(&mut u, "head 0 time"), aside);
    near(head(&mut u, "time").origin, aside);
    rest(&mut u);
    near(drawn(&mut u, "head 0 size"), head(&mut u, "size").origin);
    // Tabs change places at once; the next drag does not wait for the movement to end.
    u.main.update(u.cx, |m, cx| m.open_tab("A".into(), cx));
    u.settle();
    let ids = u.main.read_with(u.cx, |m, _| m.tabs.list.iter().map(|t| t.id).collect::<Vec<_>>());
    let place = |u: &mut Ui, i: usize| u.main.read_with(u.cx, |m, _| m.tab_place(i));
    let (a, b) = (place(&mut u, 0), place(&mut u, 1));
    let order = |u: &mut Ui| u.main.read_with(u.cx, |m, _| m.tabs.list.iter().map(|t| t.id).collect::<Vec<_>>());
    for again in 0.. {
        u.drag(a, b + point(px(20.0), px(0.0)), plain());
        u.drop(b);
        assert_eq!(order(&mut u), [ids[1], ids[0]]);
        // Taken where it is seen, on its way.
        let since = std::time::Instant::now();
        let seen = drawn(&mut u, &format!("tab {}", ids[1])) + point(px(20.0), px(10.0));
        u.drag(seen, b + point(px(90.0), px(0.0)), plain());
        let took = since.elapsed();
        u.drop(b);
        if order(&mut u) == ids {
            break;
        }
        // A busy computer may be too late for it: the movement is over, and another one is taken.
        assert!(again < 5 && took > Duration::from_millis(50), "{took:?}");
        rest(&mut u);
        u.drag(a, b + point(px(20.0), px(0.0)), plain());
        u.drop(b);
        assert_eq!(order(&mut u), ids);
        rest(&mut u);
    }
    // On the shelf, also with something in between that is not as wide.
    u.main.update(u.cx, |m, cx| m.add_to_shelf(&["A".into(), "B".into(), "C".into()], None, usize::MAX, cx));
    u.settle();
    rest(&mut u);
    let tab = u.main.read_with(u.cx, |m, _| m.shelves.tabs[0].id);
    let key = |r: &str| format!("item 0 {tab} {r}");
    let (a, b, c) = (drawn(&mut u, &key("A")), drawn(&mut u, &key("B")), drawn(&mut u, &key("C")));
    let mid = point(px(33.0), px(30.0));
    u.drag(a + mid, c + mid + point(px(20.0), px(0.0)), plain());
    rest(&mut u);
    near(drawn(&mut u, &key("B")), a);
    near(drawn(&mut u, &key("C")), b);
    u.keys("escape");
    rest(&mut u);
    near(drawn(&mut u, &key("C")), c);
    u.drop(c);
    assert_eq!(u.on_shelf()[0], ["A", "B", "C"]);
    // The side bar opens a gap where the section would go.
    let (from, to) = (u.side(SideRow::Head(sidebar::Section::Tags)), u.side(SideRow::Head(sidebar::Section::Folders)));
    let below = drawn(&mut u, "side Folder(\"A\")");
    u.drag(from, to - point(px(0.0), px(6.0)), plain());
    rest(&mut u);
    near(drawn(&mut u, "side Folder(\"A\")"), below + point(px(0.0), px(36.0)));
    u.keys("escape");
    rest(&mut u);
    near(drawn(&mut u, "side Folder(\"A\")"), below);
    u.drop(to);
    crate::win::EFFECTS.set(false);
}

#[gpui::test]
fn collections(cx: &mut TestAppContext) {
    let mut u = ui(cx, &["A/a.txt", "B/b.txt", "c.txt", "d.txt"]);
    u.menu_on(context::On::Items, &["c.txt", "A/a.txt", "A"]);
    u.pick("collect");
    u.pick("coll-with");
    u.cx.simulate_input("石集め");
    u.keys("enter");
    let (id, name) = u.main.read_with(u.cx, |m, _| (m.colls.list[0].id, m.colls.list[0].name.clone()));
    assert_eq!(name, "石集め");
    let row = SideRow::Coll(id.to_string());
    let at = u.side(row.clone());
    u.click(at, 1);
    u.listed(&["A/a.txt", "c.txt"]);
    // Dragged into it, from a folder.
    u.go("");
    let (from, to) = (u.row(0, "d.txt"), u.side(row.clone()));
    u.drag(from, to, plain());
    u.drop(to);
    assert!(u.root.join("d.txt").exists() && u.note().contains("1 件を追加"));
    u.click(to, 1);
    u.listed(&["A/a.txt", "c.txt", "d.txt"]);
    // Delete takes out of the list only.
    u.select(&["c.txt", "d.txt"]);
    u.main.update_in(u.cx, |m, w, cx| w.focus(&m.focus, cx));
    let v = u.menu_of_selection();
    assert_eq!(v[4].0, "uncollect");
    u.keys("escape delete");
    u.listed(&["A/a.txt"]);
    assert!(u.root.join("c.txt").exists() && u.root.join("d.txt").exists());
    u.keys("ctrl-z");
    u.listed(&["A/a.txt", "c.txt", "d.txt"]);
    u.keys("ctrl-y");
    u.listed(&["A/a.txt"]);
    u.keys("ctrl-z");
    // The bin takes the file, and undoing that brings it back into the list too.
    u.menu_on(context::On::Items, &["d.txt"]);
    u.pick("delete");
    u.until("binned", |m| !m.busy() && !m.entries.contains_key("d.txt"));
    u.listed(&["A/a.txt", "c.txt"]);
    u.keys("ctrl-z");
    u.listed(&["A/a.txt", "c.txt", "d.txt"]);
    // Nothing can be pasted or made here.
    u.keys("ctrl-shift-n");
    assert!(u.note().contains("コレクション") && u.main.read_with(u.cx, |m, _| !m.busy()));
    // Renamed inside of it.
    u.select(&["c.txt"]);
    u.keys("f2");
    u.cx.simulate_input("x");
    u.keys("enter");
    u.listed(&["A/a.txt", "d.txt", "x.txt"]);
    u.until("counted", |m| m.counts.get(&id.to_string()) == Some(&(3, 0)));
    // Moved by another program, it is found again; deleted, it is said to be missing.
    fs::rename(u.root.join("x.txt"), u.root.join("B/x.txt")).unwrap();
    u.listed(&["A/a.txt", "d.txt", "B/x.txt"]);
    fs::rename(u.root.join("d.txt"), u.dir.path().join("d.txt")).unwrap();
    u.until("missing", |m| m.counts.get(&id.to_string()) == Some(&(2, 1)));
    // Ones that fill themselves cannot be changed by hand.
    u.go("");
    let (from, to) = (u.row(0, "A"), u.side(SideRow::Coll("untagged".into())));
    let from = from + point(px(0.0), px(0.0));
    u.drag(from, to, plain());
    u.drop(to);
    assert!(u.note().contains("だけです") && u.main.read_with(u.cx, |m, _| !m.busy()));
    u.click(to, 1);
    u.listed(&["A/a.txt", "B/b.txt", "B/x.txt"]);
    u.select(&["A/a.txt"]);
    u.main.update_in(u.cx, |m, w, cx| w.focus(&m.focus, cx));
    u.keys("delete");
    assert!(u.note().contains("自動のコレクション") && u.root.join("A/a.txt").exists());
    u.tag("A/a.txt", "x");
    u.main.update(u.cx, |m, cx| m.marked(Ok(true), cx));
    u.listed(&["B/b.txt", "B/x.txt"]);
    u.main.update(u.cx, |m, cx| m.open_place("::recent".into(), cx));
    u.listed(&["A/a.txt", "B/b.txt", "B/x.txt"]);
    // Deleting the open one leads back to the project; it comes back with all of its files.
    u.main.update(u.cx, |m, cx| m.open_place(format!("::{id}"), cx));
    u.main.update(u.cx, |m, cx| m.delete_coll(&id.to_string(), cx));
    u.settle();
    assert_eq!(u.folder(), "");
    u.keys("ctrl-z");
    assert_eq!(u.main.read_with(u.cx, |m, _| m.colls.list[0].items.len()), 3);
}

impl Ui<'_> {
    fn menu_of_selection(&mut self) -> Vec<(String, bool)> {
        self.keys("menu");
        self.menu()
    }
}

#[gpui::test]
fn collections_from_a_search(cx: &mut TestAppContext) {
    let mut u = ui(cx, &["A/rock_1.png", "A/B/rock_2.fbx", "rock_3.txt"]);
    u.go("A");
    u.keys("ctrl-shift-f");
    u.cx.simulate_input("rock");
    u.keys("enter");
    u.listed(&["A/rock_1.png", "A/B/rock_2.fbx"]);
    u.main.update_in(u.cx, |m, w, cx| m.save_rule(w, cx));
    u.settle();
    u.keys("enter");
    let id = u.main.read_with(u.cx, |m, _| m.colls.list[0].id);
    u.main.update(u.cx, |m, cx| m.open_place(format!("::{id}"), cx));
    u.listed(&["A/rock_1.png", "A/B/rock_2.fbx"]);
    assert!(u.main.read_with(u.cx, |m, _| m.is_auto(&id.to_string())));
    // It keeps up with new files, and with its folder being renamed.
    put(&u.root.join("A/rock_0.txt"), "x");
    u.listed(&["A/rock_0.txt", "A/rock_1.png", "A/B/rock_2.fbx"]);
    u.go("");
    u.select(&["A"]);
    u.main.update_in(u.cx, |m, w, cx| w.focus(&m.focus, cx));
    u.keys("f2");
    u.cx.simulate_input("Z");
    u.keys("enter");
    u.listed(&["Z", "rock_3.txt"]);
    u.main.update(u.cx, |m, cx| m.open_place(format!("::{id}"), cx));
    u.listed(&["Z/rock_0.txt", "Z/rock_1.png", "Z/B/rock_2.fbx"]);
}

#[gpui::test]
fn folders_outside(cx: &mut TestAppContext) {
    let mut u = ui(cx, &["in.txt"]);
    let away = u.root.parent().unwrap().join("Lib");
    for f in ["Rocks/r1.txt", "Rocks/Deep/r2.txt", "top.txt"] {
        put(&away.join(f), f);
    }
    let rel = |f: &str| format!("{}{}", away.to_string_lossy().replace('\\', "/"), if f.is_empty() { String::new() } else { format!("/{f}") });
    // By dropping it on the section, as from the Explorer.
    let head = u.side(SideRow::Head(sidebar::Section::Outside));
    let paths = ExternalPaths([away.clone()].into_iter().collect());
    u.cx.simulate_event(FileDropEvent::Entered { position: head, paths });
    u.settle();
    u.cx.simulate_event(FileDropEvent::Pending { position: head });
    u.settle();
    u.cx.simulate_event(FileDropEvent::Submit { position: head });
    u.until("added", |m| m.external.dirs.len() == 1);
    assert!(away.join("top.txt").exists() && u.main.read_with(u.cx, |m, _| !m.busy()));
    let at = u.side(SideRow::Outside(rel("")));
    u.click(at, 1);
    u.listed(&[&rel("Rocks"), &rel("top.txt")]);
    // Only what is open has been read, and none of it is in the project.
    assert!(u.main.read_with(u.cx, |m, _| m.outside.entries().len() == 2 && m.entries.len() == 1));
    // Not above the registered folder.
    u.keys("alt-up");
    assert_eq!(u.folder(), rel(""));
    // No tags or collections.
    u.select(&[&rel("top.txt")]);
    u.main.update_in(u.cx, |m, w, cx| w.focus(&m.focus, cx));
    u.keys("t");
    assert!(u.note().contains("タグ"));
    let v = u.menu_of_selection();
    assert!(v.iter().any(|r| r.0 == "rename") && !v.iter().any(|r| ["tag", "collect", "color"].contains(&r.0.as_str())), "{v:?}");
    u.keys("escape");
    // Changes made elsewhere are seen; files can be renamed here, and undone.
    put(&away.join("new.txt"), "n");
    u.listed(&[&rel("Rocks"), &rel("new.txt"), &rel("top.txt")]);
    u.select(&[&rel("top.txt")]);
    u.keys("f2");
    u.cx.simulate_input("z");
    u.keys("enter");
    u.listed(&[&rel("Rocks"), &rel("new.txt"), &rel("z.txt")]);
    u.keys("ctrl-z");
    u.listed(&[&rel("Rocks"), &rel("new.txt"), &rel("top.txt")]);
    // Searched below, only while asked for; the search of the library does not look in here.
    u.keys("ctrl-shift-f");
    u.cx.simulate_input("r");
    u.until("walked", |m| m.items().len() == 3);
    u.main.update(u.cx, |m, cx| m.search.update(cx, |x, cx| x.set_text("txt", cx)));
    u.listed(&[&rel("new.txt"), &rel("Rocks/r1.txt"), &rel("Rocks/Deep/r2.txt"), &rel("top.txt")]);
    u.keys("ctrl-k");
    u.listed(&["in.txt"]);
    u.keys("escape escape");
    // Into the project from the other pane.
    u.main.update(u.cx, |m, cx| {
        m.split(false, cx);
        m.go(String::new(), cx);
        m.activate(0, cx);
    });
    u.settle();
    u.main.update(u.cx, |m, cx| m.open_place(rel("Rocks"), cx));
    u.listed(&[&rel("Rocks/Deep"), &rel("Rocks/r1.txt")]);
    let (from, to) = (u.row(0, &rel("Rocks/r1.txt")), u.main.read_with(u.cx, |m, _| m.pane_at[1].get().center()));
    u.drag(from, to, Modifiers::control());
    u.drop(to);
    u.until("copied", |m| !m.busy() && m.entries.contains_key("r1.txt"));
    assert!(away.join("Rocks/r1.txt").exists());
    // Taking the registration away leaves the folder as it is.
    u.main.update(u.cx, |m, cx| m.drop_root(&rel(""), cx));
    u.settle();
    assert_eq!(u.folder(), "");
    assert!(away.join("top.txt").exists() && u.main.read_with(u.cx, |m, _| m.external.dirs.is_empty() && m.outside.is_idle()));
}

#[gpui::test]
fn links_out_of_the_project(cx: &mut TestAppContext) {
    use super::dialog::Link;
    use places::Trouble::*;
    let mut u = ui(cx, &["in.txt"]);
    let away = u.root.parent().unwrap().join("Lib");
    for f in ["Rocks/r1.txt", "Rocks/Deep/r2.txt", "top.png", "x.txt"] {
        put(&away.join(f), f);
    }
    let rel = |f: &str| format!("{}{}", away.to_string_lossy().replace('\\', "/"), if f.is_empty() { String::new() } else { format!("/{f}") });
    let favs = |u: &mut Ui| u.main.read_with(u.cx, |m, _| m.marks.favorites().iter().map(|f| f.path.clone()).collect::<Vec<_>>());
    let shelf = |u: &mut Ui| u.main.read_with(u.cx, |m, _| m.shelves.tabs.iter().flat_map(|t| &t.items).map(|i| i.place.path.clone()).collect::<Vec<_>>());
    let look = |u: &mut Ui| {
        u.main.update(u.cx, |m, cx| {
            m.forget_programs();
            cx.notify();
        });
        u.settle();
    };
    // Not from anywhere.
    u.main.update(u.cx, |m, cx| m.add_to_shelf(&[rel("Rocks")], None, usize::MAX, cx));
    assert!(u.note().contains("登録した外部フォルダ") && shelf(&mut u).is_empty());
    u.main.update(u.cx, |m, cx| {
        m.add_outside(&[away.clone()], cx);
        m.open_place(rel(""), cx);
    });
    u.listed(&[&rel("Rocks"), &rel("top.png"), &rel("x.txt")]);
    // Offered by the menu, and for a folder and a file at once.
    u.select(&[&rel("Rocks")]);
    let v = u.menu_of_selection();
    assert!(["favorite", "shelf"].iter().all(|w| v.iter().any(|r| r.0 == *w && r.1)), "{v:?}");
    u.keys("escape");
    u.select(&[&rel("Rocks"), &rel("top.png")]);
    u.main.update(u.cx, |m, cx| {
        m.toggle_favorite(cx);
        m.add_to_shelf(&[rel("Rocks"), rel("top.png")], None, usize::MAX, cx);
    });
    u.settle();
    assert_eq!((favs(&mut u), shelf(&mut u)), (vec![rel("Rocks"), rel("top.png")], vec![rel("Rocks"), rel("top.png")]));
    // The registered folder itself, and what no list has: they are looked up first.
    u.main.update(u.cx, |m, cx| {
        m.toggle_folder_favorite(cx);
        m.add_to_shelf(&[rel("Rocks/Deep"), rel("none.txt")], None, 0, cx);
    });
    u.until("looked up", |m| m.marks.favorites().len() == 3 && m.shelves.tabs[0].items.len() == 3);
    assert_eq!((favs(&mut u)[2].clone(), shelf(&mut u)[0].clone()), (rel(""), rel("Rocks/Deep")));
    let tab = u.main.read_with(u.cx, |m, _| m.shelves.tabs[0].id);
    let open = |u: &mut Ui, l: Link, p: &str| {
        u.main.update_in(u.cx, |m, w, cx| m.open_link(l, p.into(), w, cx));
        u.settle();
    };
    // They work while their folder is not on screen.
    u.go("");
    look(&mut u);
    u.until("seen", |m| [rel("Rocks"), rel("top.png"), rel(""), rel("Rocks/Deep")].iter().all(|r| m.entry(r).is_some()));
    open(&mut u, Link::Shelf(tab), &rel("Rocks"));
    u.listed(&[&rel("Rocks/Deep"), &rel("Rocks/r1.txt")]);
    u.go("");
    open(&mut u, Link::Favorite, &rel("top.png"));
    assert!(u.main.read_with(u.cx, |m, _| m.quick.is_open() && m.dialogs.is_empty()));
    u.keys("escape");
    let n = u.main.read_with(u.cx, |m, _| m.tabs.list.len());
    u.main.update(u.cx, |m, cx| {
        m.middle = Some((Point::default(), tabs::Middle::Folder(rel("Rocks/Deep"))));
        m.middle_up(Point::default(), cx);
    });
    assert_eq!(u.main.read_with(u.cx, |m, _| m.tabs.list.len()), n + 1);
    // Carried like any other.
    u.main.update(u.cx, |m, cx| m.pick_up_shelved(tab, rel("top.png"), &MouseMoveEvent::default(), cx));
    assert_eq!(u.main.update(u.cx, |m, _| m.carry.take().unwrap().paths), [away.join("top.png")]);
    // Renaming here takes them along, and so does taking that back.
    u.main.update(u.cx, |m, cx| m.open_place(rel(""), cx));
    u.listed(&[&rel("Rocks"), &rel("top.png"), &rel("x.txt")]);
    u.select(&[&rel("Rocks")]);
    u.main.update_in(u.cx, |m, w, cx| w.focus(&m.focus, cx));
    u.keys("f2");
    u.cx.simulate_input("Stones");
    u.keys("enter");
    u.listed(&[&rel("Stones"), &rel("top.png"), &rel("x.txt")]);
    assert_eq!((favs(&mut u)[0].clone(), shelf(&mut u)), (rel("Stones"), vec![rel("Stones/Deep"), rel("Stones"), rel("top.png")]));
    u.keys("ctrl-z");
    u.listed(&[&rel("Rocks"), &rel("top.png"), &rel("x.txt")]);
    assert_eq!((favs(&mut u)[0].clone(), shelf(&mut u)[1].clone()), (rel("Rocks"), rel("Rocks")));
    // Gone elsewhere: said so, and back by itself.
    fs::rename(away.join("top.png"), away.join("other.png")).unwrap();
    look(&mut u);
    u.until("gone", |m| m.trouble(&rel("top.png")) == Some(Gone));
    open(&mut u, Link::Favorite, &rel("top.png"));
    assert!(u.main.read_with(u.cx, |m, _| matches!(m.dialogs.front(), Some(Dialog::Lost { .. }))));
    u.keys("escape");
    u.main.update(u.cx, |m, cx| m.repoint(Link::Favorite, &rel("top.png"), &away.join("other.png"), cx));
    u.until("pointed at", |m| m.marks.is_favorite(&rel("other.png")));
    fs::rename(away.join("other.png"), away.join("top.png")).unwrap();
    look(&mut u);
    u.until("back", |m| m.trouble(&rel("top.png")).is_none() && m.trouble(&rel("other.png")) == Some(Gone));
    // Taken off the list of folders: all stays, files open, and a folder asks.
    u.main.update(u.cx, |m, cx| m.drop_root(&rel(""), cx));
    u.settle();
    assert_eq!((u.folder(), favs(&mut u).len(), shelf(&mut u).len()), (String::new(), 3, 3));
    look(&mut u);
    u.until("loose", |m| m.trouble(&rel("Rocks")) == Some(Loose) && m.trouble(&rel("top.png")).is_none());
    u.main.update_in(u.cx, |m, w, cx| m.open_context(context::On::Shelf(tab), vec![rel("Rocks")], point(px(100.0), px(100.0)), w, cx));
    let ids = u.main.read_with(u.cx, |m, _| m.context_ids().into_iter().map(|r| r.0).filter(|r| r != "-").collect::<Vec<_>>().join(" "));
    assert_eq!(ids, "label bar-here gap-here unshelve open copy copy-path reveal windows");
    u.keys("escape");
    open(&mut u, Link::Shelf(tab), &rel("top.png"));
    assert!(u.main.read_with(u.cx, |m, _| m.quick.is_open()));
    u.keys("escape");
    open(&mut u, Link::Shelf(tab), &rel("Rocks"));
    assert!(u.folder().is_empty() && u.main.read_with(u.cx, |m, _| matches!(m.dialogs.front(), Some(Dialog::Lost { .. }))));
    u.main.update_in(u.cx, |m, w, cx| m.register_lost(rel("Rocks"), w, cx));
    u.listed(&[&rel("Rocks/Deep"), &rel("Rocks/r1.txt")]);
    assert_eq!(u.main.read_with(u.cx, |m, _| m.external.dirs.clone()), [rel("Rocks")]);
    // No such drive.
    let far = "//loom-no-such-host/share/a.png".to_string();
    u.main.update(u.cx, |m, cx| {
        m.outside.take_seen(vec![(far.clone(), crate::outside::Seen::Away)]);
        cx.notify();
        assert_eq!(m.trouble(&far), Some(Away));
    });
}

#[gpui::test]
fn sections_of_the_side_bar(cx: &mut TestAppContext) {
    use sidebar::Section::*;
    let mut u = ui(cx, &["A/a.txt"]);
    let heads = |u: &mut Ui| u.main.read_with(u.cx, |m, _| m.side.iter().filter_map(|r| if let SideRow::Head(x) = r { Some(*x) } else { None }).collect::<Vec<_>>());
    assert_eq!(heads(&mut u), [Favorites, Folders, Outside, Collections, Tags]);
    // Dragged above the first one, and moved with keys.
    let (from, to) = (u.side(SideRow::Head(Tags)), u.side(SideRow::Head(Favorites)) - point(px(0.0), px(8.0)));
    u.drag(from, to, plain());
    u.drop(to);
    assert_eq!(heads(&mut u), [Tags, Favorites, Folders, Outside, Collections]);
    u.keys("alt-down alt-down alt-up");
    assert_eq!(heads(&mut u), [Favorites, Tags, Folders, Outside, Collections]);
    // Dragging does not fold; a click does.
    assert!(u.main.read_with(u.cx, |m, _| m.layout.closed.is_empty()));
    let at = u.side(SideRow::Head(Folders));
    u.click(at, 1);
    assert_eq!(u.main.read_with(u.cx, |m, _| m.layout.closed.clone()), ["folders"]);
    // The menu stays open while sections are switched.
    u.menu_on(context::On::Side, &[]);
    u.keys("down down enter up enter down down enter down enter down enter");
    assert!(heads(&mut u).is_empty() && !u.menu().is_empty());
    u.keys("enter escape");
    assert_eq!(heads(&mut u), [Collections]);
    // Something new in a hidden section brings it back.
    u.main.update_in(u.cx, |m, _, cx| m.toggle_section(Collections, cx));
    u.main.update_in(u.cx, |m, w, cx| m.new_coll(&[], w, cx));
    u.settle();
    assert_eq!(heads(&mut u), [Collections]);
}

#[gpui::test]
fn own_filters_and_what_folders_offer(cx: &mut TestAppContext) {
    let mut u = ui(cx, &["A/B/rock.png", "A/rock.fbx", "tree.png", "rock.png"]);
    u.main.update_in(u.cx, |m, w, cx| m.open_form(0, false, w, cx));
    u.settle();
    // Nothing is saved without a name.
    u.keys("enter");
    assert!(u.main.read_with(u.cx, |m, _| m.form.is_some()));
    u.cx.simulate_input("岩の絵");
    // Colour, all or any, field, value.
    u.keys("tab tab tab tab");
    u.cx.simulate_input("rock");
    // The rest of the line, then a second condition: kind is a picture.
    u.keys("tab tab tab space right tab tab space");
    let conds = u.main.read_with(u.cx, |m, cx| m.form_conds(cx));
    assert_eq!(conds, "名前:rock 種類:texture");
    u.keys("tab tab tab tab tab tab tab tab enter");
    assert!(u.main.read_with(u.cx, |m, _| m.form.is_none()));
    let id = u.main.read_with(u.cx, |m, _| m.mine.list.iter().find(|f| f.name == "岩の絵").unwrap().id);
    // It is on at once.
    u.listed(&["rock.png"]);
    u.main.update(u.cx, |m, cx| m.turn_below(cx));
    u.listed(&["A/B/rock.png", "rock.png"]);
    u.main.update(u.cx, |m, cx| m.toggle_my(id, cx));
    // Other folders below follow what a folder offers, until they get a setting of their own.
    let my = format!("my:{id}");
    let sees = |u: &mut Ui, d: &str| u.main.read_with(u.cx, |m, _| (m.offers_kind(d, 0), m.offers_my(d, id)));
    u.go("A");
    u.menu_on(context::On::Offers, &[]);
    u.pick("offer:mesh");
    assert!(!u.menu().is_empty());
    u.keys("escape");
    assert_eq!((sees(&mut u, ""), sees(&mut u, "A"), sees(&mut u, "A/B")), ((true, true), (false, true), (false, true)));
    u.go("A/B");
    u.main.update(u.cx, |m, cx| m.offer("A/B", &my, cx));
    assert_eq!((sees(&mut u, "A"), sees(&mut u, "A/B")), ((false, true), (false, false)));
    u.main.update(u.cx, |m, cx| m.set_offers("A/B", None, cx));
    assert_eq!(sees(&mut u, "A/B"), (false, true));
    // Copied, and deleted with a way back.
    u.main.update(u.cx, |m, cx| m.copy_filter(id, false, cx));
    assert!(u.main.read_with(u.cx, |m, _| m.mine.list.iter().any(|f| f.name == "岩の絵 のコピー")));
    u.main.update(u.cx, |m, cx| m.delete_filter(id, false, cx));
    assert!(u.main.read_with(u.cx, |m, _| !m.mine.list.iter().any(|f| f.id == id)));
    u.main.update(u.cx, |m, cx| m.undo(false, cx));
    assert!(u.main.read_with(u.cx, |m, _| m.mine.list.iter().any(|f| f.id == id)));
}

#[gpui::test]
fn colours_of_folders(cx: &mut TestAppContext) {
    let mut u = ui(cx, &["A/B/a.txt", "c.txt"]);
    let color = |u: &mut Ui, d: &str| u.main.read_with(u.cx, |m, _| m.folders.color(d));
    let v = {
        let at = u.row(0, "A");
        u.right_click(at)
    };
    assert!(v.iter().any(|x| x == "color"));
    u.pick("color");
    let typed = |u: &mut Ui, i: usize, t: &str| {
        u.main.update_in(u.cx, |m, w, cx| {
            let i = m.picker.as_ref().unwrap().inputs[i].clone();
            i.update(cx, |i, cx| i.select_all(cx));
            w.focus(&i.read(cx).focus.clone(), cx);
        });
        u.settle();
        u.cx.simulate_input(t);
        u.settle();
    };
    let used = |u: &mut Ui| u.main.read_with(u.cx, |m, _| m.set.used.clone());
    // Seen at once, but only kept when it is chosen.
    typed(&mut u, 0, "#2f7d6b");
    assert_eq!((u.main.read_with(u.cx, |m, _| m.tint("A")), color(&mut u, "A")), (0x2f7d6b, None));
    u.keys("escape");
    assert!(u.main.read_with(u.cx, |m, _| m.picker.is_none() && m.tint("A") == th().folder[0]) && used(&mut u).is_empty());
    let open = |u: &mut Ui, v: &[&str]| {
        u.menu_on(context::On::Items, v);
        u.pick("color");
    };
    open(&mut u, &["A"]);
    typed(&mut u, 0, "#0047a0");
    u.keys("enter");
    // One of those that are always there is not remembered.
    assert_eq!((color(&mut u, "A"), color(&mut u, "A/B"), used(&mut u).len()), (Some(0x0047a0), None, 0));
    open(&mut u, &["A"]);
    typed(&mut u, 3, "161");
    u.keys("enter");
    assert_eq!((color(&mut u, "A"), used(&mut u)), (Some(0x0047a1), vec![0x0047a1]));
    // Keys in the area and the strip; Tab stays in the panel.
    open(&mut u, &["A"]);
    u.keys("down");
    assert!(u.main.read_with(u.cx, |m, _| m.picker.as_ref().unwrap().rgb & 0xff) < 0xa1);
    for _ in 0..40 {
        u.keys("tab");
        assert!(u.main.update_in(u.cx, |m, w, cx| w.focused(cx).is_some_and(|f| f != m.focus)));
    }
    u.main.update(u.cx, |m, cx| m.turn_picker(picker::Page::Signs, cx));
    u.settle();
    u.main.update(u.cx, |m, cx| m.turn_picker(picker::Page::Windows, cx));
    u.settle();
    // An icon is seen at once. The panel stays, also after a click beside it, and a click there does nothing else.
    let icon = |u: &mut Ui| u.main.read_with(u.cx, |m, _| (m.icon_of_folder("A"), m.folders.icon("A").map(str::to_string)));
    let sign = Some("glyph:E80F".to_string());
    u.main.update(u.cx, |m, cx| m.choose_icon(Some("glyph:E80F".into()), cx));
    u.settle();
    let beside = point(px(1200.0), px(600.0));
    u.cx.simulate_mouse_down(beside, MouseButton::Left, Modifiers::default());
    u.cx.simulate_mouse_up(beside, MouseButton::Left, Modifiers::default());
    u.settle();
    assert!(u.main.read_with(u.cx, |m, _| m.picker.is_some() && m.tabs.cur().selected.len() == 1));
    assert_eq!(icon(&mut u), (sign.clone(), None));
    u.keys("escape");
    assert_eq!(icon(&mut u), (None, None));
    open(&mut u, &["A"]);
    u.main.update(u.cx, |m, cx| m.choose_icon(Some("glyph:E80F".into()), cx));
    u.settle();
    u.main.update_in(u.cx, |m, w, cx| m.save_picker(w, cx));
    u.settle();
    // The colour was not touched.
    assert_eq!(icon(&mut u), (sign.clone(), sign));
    assert_eq!(color(&mut u, "A"), Some(0x0047a1));
    open(&mut u, &["A"]);
    typed(&mut u, 0, "#0047a0");
    u.keys("enter");
    u.select(&["A"]);
    u.main.update_in(u.cx, |m, w, cx| w.focus(&m.focus, cx));
    u.keys("f2");
    u.cx.simulate_input("Z");
    u.keys("enter");
    u.listed(&["Z", "c.txt"]);
    assert_eq!((color(&mut u, "A"), color(&mut u, "Z")), (None, Some(0x0047a0)));
    assert_eq!(u.main.read_with(u.cx, |m, _| m.folders.icon("Z").map(str::to_string)), Some("glyph:E80F".into()));
    open(&mut u, &["Z"]);
    u.main.update_in(u.cx, |m, w, cx| m.choose_color(th().folder[0], w, cx));
    u.settle();
    assert!(u.main.read_with(u.cx, |m, _| m.picker.is_some()) && color(&mut u, "Z").is_some());
    u.main.update_in(u.cx, |m, w, cx| m.save_picker(w, cx));
    u.settle();
    assert_eq!(color(&mut u, "Z"), None);
    // The accent: the whole app shows it, and gets the old one back.
    let accent = |u: &mut Ui| u.main.read_with(u.cx, |m, _| (th().accent, m.set.look.accent));
    let before = accent(&mut u).1;
    for (key, want) in [("escape", (before, before)), ("enter", (0xc2563f, 0xc2563f))] {
        u.main.update_in(u.cx, |m, w, cx| m.open_picker(picker::For::Accent, point(px(300.0), px(200.0)), w, cx));
        u.settle();
        typed(&mut u, 0, "#c2563f");
        assert_eq!(accent(&mut u), (0xc2563f, before));
        u.keys(key);
        assert_eq!(accent(&mut u), want);
    }
    assert_eq!(used(&mut u), [0xc2563f, 0x0047a1]);
    u.main.update_in(u.cx, |m, w, cx| m.restyle(|l| l.accent = before, w, cx));
}

// ---- settings ----

#[gpui::test]
fn settings_are_one_tab(cx: &mut TestAppContext) {
    use super::setup::{PAGES, Page};
    let mut u = ui(cx, &["A/a.png", "B/b.png"]);
    u.keys("ctrl-,");
    let front = |u: &mut Ui| u.main.read_with(u.cx, |m, _| m.setup_front());
    assert!(front(&mut u) && u.main.read_with(u.cx, |m, _| m.dialogs.is_empty()));
    // Every page is drawn, with keys that reach it, in a small and a large window and at every scale.
    for (w, h) in [(860.0, 480.0), (1440.0, 900.0)] {
        u.cx.simulate_resize(size(px(w), px(h)));
        for scale in [80, 150, 100] {
            u.main.update_in(u.cx, |m, w, cx| m.restyle(|l| l.scale = scale, w, cx));
            for (p, _) in PAGES {
                u.main.update(u.cx, |m, cx| m.turn_page(p, cx));
                u.settle();
                u.keys("tab tab shift-tab");
            }
        }
    }
    // Going to a folder leaves it, and it comes back as it was.
    u.main.update(u.cx, |m, cx| m.turn_page(Page::Keys, cx));
    u.go("A");
    assert!(!front(&mut u) && u.main.read_with(u.cx, |m, _| m.setup.is_some()));
    u.keys("ctrl-,");
    assert!(front(&mut u) && u.main.read_with(u.cx, |m, _| m.setup.as_ref().unwrap().page == Page::Keys));
    // Files that cannot be seen are not touched.
    u.main.update(u.cx, |m, _| m.tabs.cur_mut().selected = ["A/a.png".to_string()].into());
    u.keys("delete f2 space ctrl-a");
    assert!(u.main.read_with(u.cx, |m, _| !m.busy() && m.files.renaming.is_none() && !m.quick.is_open()));
    u.keys("ctrl-w");
    assert!(u.main.read_with(u.cx, |m, _| m.setup.is_none() && m.tabs.list.len() == 1));
    u.listed(&["A/a.png"]);
    // The keyboard is with the files again.
    u.keys("ctrl-, tab tab ctrl-w ctrl-a");
    assert_eq!(u.main.read_with(u.cx, |m, _| m.selection()), ["A/a.png"]);
}

#[gpui::test]
fn settings_by_keyboard(cx: &mut TestAppContext) {
    use super::setup::Page;
    let mut u = ui(cx, &["a.png"]);
    u.keys("ctrl-,");
    // The first stop is the list of pages: down to the third one.
    u.keys("tab tab tab");
    u.press("enter");
    assert!(u.main.read_with(u.cx, |m, _| m.setup.as_ref().unwrap().page == Page::Look), "{:?}", u.main.read_with(u.cx, |m, _| m.setup.as_ref().unwrap().page));
    // Behind the six pages come the explanation and the two plain backgrounds; the second one is taken.
    u.keys("tab tab tab tab tab tab");
    u.press("space");
    assert!(u.main.read_with(u.cx, |m, _| m.set.look.gradient));
    // And behind the scenes the tints.
    u.keys("tab tab tab tab tab tab tab tab tab");
    u.press("space");
    assert_eq!(u.main.read_with(u.cx, |m, _| m.set.look.tint.clone()), "bluegray");
}

#[gpui::test]
fn changing_a_key(cx: &mut TestAppContext) {
    let mut u = ui(cx, &["a.png", "b.png"]);
    let ask = |u: &mut Ui, id: &'static str| u.main.update_in(u.cx, |m, w, cx| m.record(id, w, cx));
    u.keys("ctrl-,");
    u.main.update(u.cx, |m, cx| m.turn_page(super::setup::Page::Keys, cx));
    u.settle();
    // Esc gives up; a basic key is refused; one in use asks.
    ask(&mut u, "quick");
    u.keys("escape");
    let of = |u: &mut Ui, id: &str| u.main.read_with(u.cx, |m, _| m.set.keys.of(id).to_string());
    assert_eq!(of(&mut u, "quick"), "Space");
    ask(&mut u, "quick");
    u.keys("ctrl-c");
    assert!(u.main.read_with(u.cx, |m, _| m.setup.as_ref().unwrap().clash.as_ref().unwrap().2.is_none()));
    ask(&mut u, "quick");
    u.keys("f2");
    assert_eq!(u.main.read_with(u.cx, |m, _| m.setup.as_ref().unwrap().clash.clone()), Some(("quick", "F2".into(), Some("rename"))));
    assert_eq!(of(&mut u, "quick"), "Space");
    u.main.update(u.cx, |m, cx| m.set_key("quick", "F2", cx));
    assert_eq!((of(&mut u, "quick"), of(&mut u, "rename")), ("F2".into(), "".into()));
    ask(&mut u, "rename");
    u.keys("ctrl-shift-r");
    // The keys do what they say now.
    u.keys("ctrl-w");
    u.select(&["a.png"]);
    u.keys("ctrl-shift-r");
    assert!(u.main.read_with(u.cx, |m, _| m.files.renaming.is_some()));
    u.keys("escape ctrl-a");
    u.main.update(u.cx, |m, cx| {
        m.set.keys.reset();
        cx.notify();
    });
    // A letter is text while something is typed, a command otherwise.
    u.main.update(u.cx, |m, _| m.set.keys.set("tiles", "G"));
    u.keys("ctrl-f");
    u.cx.simulate_input("g");
    u.keys("g");
    assert!(u.main.read_with(u.cx, |m, _| m.tabs.cur().p.view == ViewMode::List && m.tabs.cur().query.text.starts_with('g')));
    u.keys("escape escape g");
    assert!(u.main.read_with(u.cx, |m, _| m.tabs.cur().p.view == ViewMode::Tile));
}

#[gpui::test]
fn folders_remember_how_they_are_shown(cx: &mut TestAppContext) {
    use loom_catalog::{Seen, SortKey};
    let mut u = ui(cx, &["A/x/a.png", "A/b.png", "B/c.png"]);
    let now = |u: &mut Ui| u.main.read_with(u.cx, |m, _| (m.tabs.cur().p.view, m.tabs.cur().p.sort));
    u.go("A");
    u.keys("ctrl-1");
    u.main.update(u.cx, |m, cx| m.sort_by(SortKey::Size, cx));
    // Below it is the same, beside it is not.
    u.go("A/x");
    assert_eq!(now(&mut u), (ViewMode::Tile, SortKey::Size));
    u.keys("ctrl-2");
    u.go("B");
    assert_eq!(now(&mut u), (ViewMode::List, SortKey::Name));
    u.go("A");
    assert_eq!(now(&mut u), (ViewMode::Tile, SortKey::Size));
    u.go("A/x");
    assert_eq!(now(&mut u), (ViewMode::List, SortKey::Size));
    // The other pane shows the same folder in its own way until it is opened again.
    u.keys("ctrl-shift-h ctrl-1");
    assert_eq!(u.main.read_with(u.cx, |m, _| [m.tabs.pane(0).p.view, m.tabs.pane(1).p.view]), [ViewMode::List, ViewMode::Tile]);
    // The order too, with its direction, and only for this folder; the two panes each keep theirs.
    let sorts = |u: &mut Ui| u.main.read_with(u.cx, |m, _| [0, 1].map(|i| (m.tabs.pane(i).p.sort, m.tabs.pane(i).p.descending)));
    let old = sorts(&mut u)[0];
    u.main.update(u.cx, |m, cx| m.sort_now(SortKey::Modified, true, cx));
    assert_eq!(sorts(&mut u), [old, (SortKey::Modified, true)]);
    u.go("B");
    assert_eq!(sorts(&mut u)[1], (SortKey::Name, false));
    u.go("A/x");
    assert_eq!(sorts(&mut u)[1], (SortKey::Modified, true));
    u.main.update(u.cx, |m, cx| m.sort_now(SortKey::Size, old.1, cx));
    // It goes along when a folder is renamed.
    u.keys("ctrl-shift-w");
    fs::rename(u.root.join("A"), u.root.join("Z")).unwrap();
    u.until("renamed", |m| m.entries.contains_key("Z/b.png") && !m.entries.contains_key("A"));
    u.go("B");
    u.go("Z");
    assert_eq!(now(&mut u), (ViewMode::Tile, SortKey::Size));
    // The same for all: what is seen now holds everywhere, and switching back brings the old ones back.
    u.main.update(u.cx, |m, cx| m.turn_memory(Seen::View, cx));
    u.go("B");
    assert_eq!(now(&mut u), (ViewMode::Tile, SortKey::Name));
    u.main.update(u.cx, |m, cx| m.turn_memory(Seen::View, cx));
    u.go("Z/x");
    assert_eq!(now(&mut u).0, ViewMode::Tile);
    u.main.update(u.cx, |m, cx| m.forget_view(Seen::View, cx));
    assert!(u.main.read_with(u.cx, |m, _| m.folders.view_from("Z/x", Seen::View) == Some("Z")));
}

#[gpui::test]
fn choosing_columns(cx: &mut TestAppContext) {
    let mut u = ui(cx, &["a.png", "b.png", "D/c.png"]);
    let now = |u: &mut Ui| u.main.read_with(u.cx, |m, _| m.columns_in(&m.tabs.cur().p).join(" "));
    assert_eq!(now(&mut u), "name time size kind");
    let head = u.main.read_with(u.cx, |m, _| m.pane_at[0].get().origin + point(px(60.0), px(16.0)));
    let ids = u.right_click(head);
    assert!(ids.contains(&"column:tags".to_string()) && ids.contains(&"columns-order".to_string()), "{ids:?}");
    // The menu stays for more than one.
    let at = |u: &mut Ui, id: &str| u.main.read_with(u.cx, |m, _| m.context_ids().iter().position(|r| r.0 == id).unwrap());
    for id in ["column:size", "column:time", "column:tags"] {
        let i = at(&mut u, id);
        u.main.update_in(u.cx, |m, w, cx| m.choose(i, w, cx));
        u.settle();
    }
    assert!(u.main.read_with(u.cx, |m, _| m.context.is_some()));
    assert_eq!(now(&mut u), "name kind tags");
    // The one that was clicked goes to the right, and the one that the keyboard is at to the left.
    let i = at(&mut u, "column-right");
    u.main.update_in(u.cx, |m, w, cx| m.choose(i, w, cx));
    assert_eq!(now(&mut u), "kind name tags");
    // The keyboard goes down to it.
    for _ in 0..12 {
        if now(&mut u) == "kind name tags" {
            u.keys("down right");
        }
    }
    assert_eq!(now(&mut u), "name kind tags");
    u.keys("escape");
}

#[gpui::test]
fn moving_columns(cx: &mut TestAppContext) {
    use loom_catalog::SortKey;
    let mut u = ui(cx, &["a.png", "b.png", "D/c.png"]);
    let now = |u: &mut Ui| u.main.read_with(u.cx, |m, _| m.columns_in(&m.tabs.cur().p).join(" "));
    let head = |u: &mut Ui, id: &str| u.main.read_with(u.cx, |m, _| m.head_places(0).into_iter().find(|h| h.0 == id).unwrap().1);
    let sort = |u: &mut Ui| u.main.read_with(u.cx, |m, _| (m.tabs.cur().p.sort, m.tabs.cur().p.descending));
    let drag = |u: &mut Ui, from: Point<Pixels>, to: Point<Pixels>| {
        u.cx.simulate_mouse_down(from, MouseButton::Left, Modifiers::default());
        for p in [from + point(px(6.0), px(0.0)), to] {
            u.cx.simulate_mouse_move(p, MouseButton::Left, Modifiers::default());
            u.settle();
        }
    };
    // Before the name; nothing is sorted by that.
    let (from, to) = (head(&mut u, "kind").center(), head(&mut u, "name").origin + point(px(4.0), px(8.0)));
    drag(&mut u, from, to);
    assert_eq!(now(&mut u), "name time size kind");
    u.drop(to);
    assert_eq!((now(&mut u), sort(&mut u)), ("kind name time size".into(), (SortKey::Name, false)));
    // Over the near end of a wide neighbour is enough.
    let (from, to) = (head(&mut u, "name").left() + px(20.0), head(&mut u, "time"));
    drag(&mut u, point(from, to.center().y), to.center());
    u.drop(to.center());
    assert_eq!(now(&mut u), "kind time name size");
    let (b, from) = (head(&mut u, "name"), head(&mut u, "size").center());
    drag(&mut u, from, point(b.right() - px(50.0), b.center().y));
    u.drop(b.center());
    assert_eq!(now(&mut u), "kind time size name");
    u.main.update(u.cx, |m, cx| {
        m.place_column("name", Some("time"), cx);
        m.place_column("size", None, cx);
    });
    u.settle();
    // To the end, let go below the heads.
    let (from, to) = (head(&mut u, "time").center(), head(&mut u, "size").center() + point(px(30.0), px(80.0)));
    drag(&mut u, from, to);
    u.drop(to);
    assert_eq!((now(&mut u), sort(&mut u)), ("kind name size time".into(), (SortKey::Name, false)));
    // Back to where it came from, and given up with Esc: nothing.
    let at = head(&mut u, "size").center();
    drag(&mut u, at, at);
    u.drop(at);
    let to = head(&mut u, "kind").origin + point(px(4.0), px(8.0));
    drag(&mut u, at, to);
    u.keys("escape");
    u.drop(at);
    assert_eq!((now(&mut u), sort(&mut u)), ("kind name size time".into(), (SortKey::Name, false)));
    // A trembling hand still sorts.
    u.cx.simulate_mouse_down(at, MouseButton::Left, Modifiers::default());
    u.cx.simulate_mouse_move(at + point(px(3.0), px(0.0)), MouseButton::Left, Modifiers::default());
    u.drop(at + point(px(3.0), px(0.0)));
    assert_eq!((now(&mut u), sort(&mut u)), ("kind name size time".into(), (SortKey::Size, true)));
    // The folder keeps it, and those below follow.
    u.go("D");
    assert_eq!(now(&mut u), "kind name size time");
    u.main.update(u.cx, |m, cx| m.turn_column("dims", cx));
    u.go("");
    assert_eq!(now(&mut u), "kind name size time");
    u.go("D");
    assert_eq!(now(&mut u), "kind name size time dims");
    u.main.update(u.cx, |m, cx| m.first_columns(cx));
    assert_eq!(now(&mut u), "name time size kind");
    u.main.update(u.cx, |m, cx| m.turn_column("dims", cx));
    // Too many for the pane: all are there, as wide as they should be, and heads and rows move sideways together.
    for id in ["tags", "tris", "path", "added"] {
        u.main.update(u.cx, |m, cx| m.turn_column(id, cx));
    }
    u.cx.simulate_resize(size(px(860.0), px(480.0)));
    u.settle();
    let (name, last) = (head(&mut u, "name"), head(&mut u, "added"));
    assert!(name.size.width >= px(120.0) && last.size.width == px(108.0) && last.right() > px(860.0), "{name:?} {last:?}");
    let at = u.row(0, "D/c.png");
    u.cx.simulate_event(ScrollEvent { position: at, delta: ScrollDelta::Pixels(point(px(-120.0), px(0.0))), ..Default::default() });
    u.settle();
    assert_eq!(head(&mut u, "name").left(), name.left() - px(120.0));
    u.cx.simulate_event(ScrollEvent { position: at, delta: ScrollDelta::Pixels(point(px(0.0), px(-120.0))), ..Default::default() });
    u.settle();
    assert_eq!(head(&mut u, "name").left(), name.left() - px(120.0));
    for id in ["tags", "tris", "path", "added"] {
        u.main.update(u.cx, |m, cx| m.turn_column(id, cx));
    }
    // The files are drawn in every order, with the folder beside the name too.
    u.cx.simulate_resize(size(px(1440.0), px(900.0)));
    u.keys("ctrl-k");
    u.cx.simulate_input("png");
    u.settle();
    let (name, next) = (head(&mut u, "name"), head(&mut u, "time"));
    assert!(next.left() - name.right() > px(100.0));
}

#[gpui::test]
fn widths_of_columns(cx: &mut TestAppContext) {
    use loom_catalog::SortKey;
    let mut u = ui(cx, &["a.png", "とても長い名前のファイルです、とても長い名前のファイルです.png", "D/c.png"]);
    let head = |u: &mut Ui, id: &str| u.main.read_with(u.cx, |m, _| m.head_places(0).into_iter().find(|h| h.0 == id).unwrap().1);
    let wide = |u: &mut Ui, id: &str| f32::from(head(u, id).size.width);
    let edge = |u: &mut Ui, id: &str| {
        let b = head(u, id);
        point(b.right() + px(8.0), b.center().y)
    };
    let drag = |u: &mut Ui, from: Point<Pixels>, by: f32| {
        u.cx.simulate_mouse_down(from, MouseButton::Left, Modifiers::default());
        for x in [1.0, by / 2.0, by] {
            u.cx.simulate_mouse_move(from + point(px(x), px(0.0)), MouseButton::Left, Modifiers::default());
            u.settle();
        }
    };
    let sort = |u: &mut Ui| u.main.read_with(u.cx, |m, _| (m.tabs.cur().p.sort, m.tabs.cur().p.descending));
    let filled = wide(&mut u, "name");
    // A click settles nothing and sorts nothing.
    let at = edge(&mut u, "time");
    u.click(at, 1);
    assert!(u.main.read_with(u.cx, |m, _| m.tabs.cur().p.columns.is_none()));
    // The border stays with the mouse; what is right of it goes along, what is left stays.
    let (time, size_at) = (head(&mut u, "time"), head(&mut u, "size").left());
    drag(&mut u, at, 30.0);
    assert_eq!((head(&mut u, "time").left(), wide(&mut u, "time"), head(&mut u, "size").left()), (time.left(), 138.0, size_at + px(30.0)));
    u.drop(at + point(px(30.0), px(0.0)));
    assert_eq!((wide(&mut u, "name"), sort(&mut u)), (filled, (SortKey::Name, false)));
    // Rows and heads stay together when the list is wider than the pane, and the least widths hold.
    let at = edge(&mut u, "name");
    drag(&mut u, at, -2000.0);
    u.drop(at);
    assert_eq!(wide(&mut u, "name"), 120.0);
    let at = edge(&mut u, "size");
    drag(&mut u, at, -500.0);
    u.drop(at);
    assert_eq!(wide(&mut u, "size"), 40.0);
    // Esc gives it up.
    let at = edge(&mut u, "kind");
    drag(&mut u, at, 50.0);
    assert_eq!(wide(&mut u, "kind"), 114.0);
    u.keys("escape");
    u.drop(at);
    assert_eq!(wide(&mut u, "kind"), 64.0);
    // Arrow keys after a click on it, until Esc; then they are for the files again.
    u.click(at, 1);
    u.keys("right right left");
    assert_eq!(wide(&mut u, "kind"), 72.0);
    u.keys("escape right");
    assert_eq!((wide(&mut u, "kind"), u.main.read_with(u.cx, |m, _| m.selection().len())), (72.0, 1));
    // The heads can still be moved, and take their widths along.
    let (from, to) = (head(&mut u, "time").center(), head(&mut u, "name").origin + point(px(4.0), px(8.0)));
    u.cx.simulate_mouse_down(from, MouseButton::Left, Modifiers::default());
    for p in [from - point(px(6.0), px(0.0)), to] {
        u.cx.simulate_mouse_move(p, MouseButton::Left, Modifiers::default());
        u.settle();
    }
    u.drop(to);
    assert_eq!((u.main.read_with(u.cx, |m, _| m.columns_in(&m.tabs.cur().p).join(" ")), wide(&mut u, "time")), ("time name size kind".into(), 138.0));
    // Folders below follow until they have their own.
    u.go("D");
    assert_eq!((wide(&mut u, "time"), wide(&mut u, "name")), (138.0, 120.0));
    let at = edge(&mut u, "time");
    drag(&mut u, at, 20.0);
    u.drop(at);
    u.go("");
    assert_eq!(wide(&mut u, "time"), 138.0);
    u.go("D");
    assert_eq!(wide(&mut u, "time"), 158.0);
    u.go("");
    // To the content, by a double click.
    let at = edge(&mut u, "name");
    u.click(at, 2);
    let w = wide(&mut u, "name");
    assert!(w > 200.0 && w < 900.0, "{w}");
    // For all folders alike.
    u.main.update(u.cx, |m, cx| m.turn_memory(loom_catalog::Seen::Columns, cx));
    u.go("D");
    assert_eq!((wide(&mut u, "time"), wide(&mut u, "name")), (138.0, w));
    let at = edge(&mut u, "time");
    drag(&mut u, at, -20.0);
    u.drop(at);
    u.go("");
    assert_eq!(wide(&mut u, "time"), 118.0);
    // As at first: the name fills the pane again.
    u.main.update(u.cx, |m, cx| m.first_columns(cx));
    u.settle();
    assert_eq!((wide(&mut u, "name"), wide(&mut u, "time")), (filled, 108.0));
    // The folder beside the name, where files of several folders are listed, has a border as well.
    u.keys("escape");
    u.main.update_in(u.cx, |m, w, cx| {
        m.tabs.cur_mut().p.folder = "::recent".into();
        m.relist();
        m.settle(w, cx);
        cx.notify();
    });
    u.settle();
    let before = head(&mut u, "time").left();
    let at = point(before - px(8.0), head(&mut u, "time").center().y);
    drag(&mut u, at, 30.0);
    u.drop(at + point(px(30.0), px(0.0)));
    assert_eq!(head(&mut u, "time").left(), before + px(30.0));
}

#[gpui::test]
fn paths_with_a_variable(cx: &mut TestAppContext) {
    let mut u = ui(cx, &["Tex/岩 a.png", "Tex/b.png"]);
    let file = u.root.join("loom.project.json");
    let clip = |u: &mut Ui| u.cx.read_from_clipboard().and_then(|c| c.text());
    u.go("Tex");
    u.select(&["Tex/b.png", "Tex/岩 a.png"]);
    u.keys("ctrl-shift-e");
    // Nothing is written before the user has said so.
    assert!(u.main.read_with(u.cx, |m, _| matches!(m.dialogs.front(), Some(Dialog::Variable { .. }))) && !file.exists());
    u.cx.simulate_input("1x");
    u.keys("enter");
    assert!(!file.exists() && u.main.read_with(u.cx, |m, _| matches!(m.dialogs.front(), Some(Dialog::Variable { error: Some(_), .. }))));
    u.keys("backspace backspace");
    u.cx.simulate_input("$TEST_PROJ");
    u.keys("enter");
    assert_eq!(u.main.read_with(u.cx, |m, cx| match m.dialogs.front() { Some(Dialog::Variable { error, input, .. }) => Some((error.clone(), input.read(cx).text().to_string())), _ => None }), None);
    assert_eq!(clip(&mut u).as_deref(), Some("$TEST_PROJ/Tex/b.png\n$TEST_PROJ/Tex/岩 a.png"));
    assert!(fs::read_to_string(&file).unwrap().contains("\"variable\": \"TEST_PROJ\""));
    u.keys("escape");
    u.main.update(u.cx, |m, _| m.tabs.cur_mut().selected.clear());
    u.keys("ctrl-shift-e");
    assert_eq!(clip(&mut u).as_deref(), Some("$TEST_PROJ/Tex"));
    // The page keeps what others have written there.
    fs::write(&file, "{\"ignore\":[\"x\"],\"later\":1,\"variable\":\"TEST_PROJ\"}").unwrap();
    u.keys("ctrl-,");
    u.main.update(u.cx, |m, cx| {
        m.turn_page(super::setup::Page::Project, cx);
        let i = m.setup.as_ref().unwrap().name.clone();
        i.update(cx, |i, cx| i.set_text("遺跡", cx));
        m.save_shared(cx);
    });
    u.settle();
    let text = fs::read_to_string(&file).unwrap();
    assert!(["later", "\"x\"", "遺跡", "TEST_PROJ"].iter().all(|x| text.contains(x)), "{text}");
    assert_eq!(u.main.read_with(u.cx, |m, _| m.open.as_ref().unwrap().project.name.clone()), "遺跡");
    // Not outside of the project.
    u.main.update_in(u.cx, |m, w, cx| m.copy_var(&["C:/x/y.png".into()], w, cx));
    assert!(u.main.read_with(u.cx, |m, _| m.dialogs.is_empty() && m.note.as_ref().unwrap().contains("外のファイル")));
}

#[gpui::test]
fn bars_on_the_shelf(cx: &mut TestAppContext) {
    let mut u = ui(cx, &["A/a.png", "B/b.png", "C/c.png"]);
    u.main.update(u.cx, |m, cx| m.add_to_shelf(&["A".into(), "B".into()], None, usize::MAX, cx));
    u.settle();
    let shelf = |u: &mut Ui| u.main.read_with(u.cx, |m, _| m.shelves.tabs[0].items.iter().map(|i| i.label().to_string()).collect::<Vec<_>>().join(" "));
    let (left, y) = u.main.read_with(u.cx, |m, _| (m.shelf_left(), m.shelf_tab_at(0).y + px(40.0)));
    let at = |x: f32| point(left + px(x), y);
    // On B: before it. On the empty part: at the end.
    let ids = u.right_click(at(8.0 + 70.0 + 30.0));
    assert!(ids.contains(&"bar-here".into()) && ids.contains(&"gap-here".into()), "{ids:?}");
    let i = ids.iter().position(|i| i == "bar-here").unwrap();
    u.main.update_in(u.cx, |m, w, cx| m.choose(i, w, cx));
    u.settle();
    assert_eq!(shelf(&mut u), "A 区切り棒 B");
    let ids = u.right_click(at(500.0));
    let i = ids.iter().position(|i| i == "gap-here").unwrap();
    u.main.update_in(u.cx, |m, w, cx| m.choose(i, w, cx));
    u.settle();
    assert_eq!(shelf(&mut u), "A 区切り棒 B すき間");
    // It has the keyboard now. It cannot be opened or renamed.
    u.keys("enter f2");
    assert!(u.main.read_with(u.cx, |m, _| m.naming.is_none() && m.dialogs.is_empty() && m.tabs.cur().p.folder.is_empty()));
    u.keys("alt-left");
    assert_eq!(shelf(&mut u), "A 区切り棒 すき間 B");
    u.keys("delete");
    assert_eq!(shelf(&mut u), "A 区切り棒 B");
    u.keys("ctrl-z");
    assert_eq!(shelf(&mut u), "A 区切り棒 すき間 B");
    // The line is 11 wide, behind A: dragged before A.
    let bar = at(8.0 + 66.0 + 4.0 + 5.0);
    let ids = u.right_click(bar);
    assert_eq!(ids[..3], ["bar-turn", "bar-left", "bar-right"]);
    u.keys("escape");
    u.drag(bar, at(12.0), Modifiers::default());
    u.drop(at(12.0));
    assert_eq!(shelf(&mut u), "区切り棒 A すき間 B");
    // To another tab, and out of the window without harm.
    u.main.update_in(u.cx, |m, w, cx| {
        m.new_shelf(w, cx);
        m.naming = None;
        let id = m.shelves.tabs[0].id;
        m.show_shelf(id);
        cx.notify();
    });
    u.settle();
    let to = u.main.read_with(u.cx, |m, _| m.shelf_tab_at(1));
    u.drag(at(8.0 + 5.0), to, Modifiers::default());
    u.drop(to);
    assert_eq!((shelf(&mut u), u.main.read_with(u.cx, |m, _| m.shelves.tabs[1].items.len())), ("A すき間 B".into(), 1));
    // It turns into the other kind, and lives through a rename of its neighbours.
    let gap = at(8.0 + 66.0 + 4.0 + 9.0);
    let ids = u.right_click(gap);
    assert_eq!(ids[0], "bar-turn");
    u.keys("down enter");
    assert_eq!(shelf(&mut u), "A 区切り棒 B");
    fs::rename(u.root.join("A"), u.root.join("Q")).unwrap();
    u.until("renamed", |m| m.entries.contains_key("Q") && !m.entries.contains_key("A"));
    assert_eq!(shelf(&mut u), "Q 区切り棒 B");
}

#[gpui::test]
fn tools_in_another_order(cx: &mut TestAppContext) {
    let mut u = ui(cx, &["a.png"]);
    u.main.update(u.cx, |m, cx| {
        m.arranging = true;
        cx.notify();
    });
    u.settle();
    // The files get what is left, in one pane and in two.
    let end = |u: &mut Ui, i: usize| u.main.read_with(u.cx, |m, _| m.pane_at[i].get().bottom());
    let low = u.cx.update(|w, _| w.viewport_size().height);
    assert!(end(&mut u, 0) < low - px(50.0), "{:?} {low:?}", end(&mut u, 0));
    u.keys("ctrl-shift-j");
    u.settle();
    assert!(end(&mut u, 1) < low - px(50.0) && end(&mut u, 0) < end(&mut u, 1), "{:?} {low:?}", end(&mut u, 1));
    u.keys("ctrl-shift-w");
    let top = |u: &mut Ui| u.main.read_with(u.cx, |m, _| m.set.bars.top.join(" "));
    let first = top(&mut u);
    // By keyboard: the first stop is the "?", then the button that puts everything back, then "done", then the way to the right of the first part.
    u.keys("tab tab tab tab tab");
    u.press("enter");
    assert_ne!(top(&mut u), first);
    assert!(top(&mut u).starts_with("forward back up path"), "{}", top(&mut u));
    // By mouse: over another part they change places, and stay so until the mouse has left it.
    u.main.update(u.cx, |m, cx| {
        (m.drag, m.part) = (Some(Drag::Part), Some(("back".into(), None)));
        m.part_over("forward", cx);
        m.part_over("forward", cx);
        m.part_over("view", cx);
    });
    assert_eq!(top(&mut u), first);
    u.main.update_in(u.cx, |m, w, cx| {
        m.mouse_up(w, cx);
        ["filter", "view", "back"].iter().for_each(|x| m.set.bars.take(x));
        cx.notify();
    });
    u.settle();
    // What has no button still has its key.
    u.keys("escape ctrl-shift-l ctrl-1");
    assert!(u.main.read_with(u.cx, |m, _| !m.arranging && m.tabs.cur().filters_open && m.tabs.cur().p.view == ViewMode::Tile));
    u.keys("ctrl-shift-o");
    assert!(u.main.read_with(u.cx, |m, _| m.context.is_some()));
}

#[gpui::test]
fn folders_in_an_order_of_their_own(cx: &mut TestAppContext) {
    let mut u = ui(cx, &["A/1/a.png", "A/2/a.png", "B/b.png", "C/c.png"]);
    let tree = |u: &mut Ui| u.main.read_with(u.cx, |m, _| m.tree.iter().map(|r| r.rel.clone()).filter(|r| !r.is_empty()).collect::<Vec<_>>().join(" "));
    u.main.update(u.cx, |m, cx| {
        m.fold_folder("A", cx);
        m.fold_folder("A", cx);
    });
    let before = tree(&mut u);
    let start = u.main.read_with(u.cx, |m, _| m.side_list.bounds_for_item(m.side.iter().position(|r| *r == SideRow::Folder("C".into())).unwrap()).unwrap().center());
    let up = start - point(px(0.0), px(40.0));
    // Off: dragging does nothing.
    u.drag(start, up, Modifiers::default());
    u.drop(up);
    assert_eq!(tree(&mut u), before);
    u.main.update(u.cx, |m, _| m.set.tree_order = true);
    u.drag(start, up, Modifiers::default());
    u.drop(up);
    assert_eq!(tree(&mut u), "A C B");
    assert!(u.root.join("C/c.png").is_file() && u.root.join("B").is_dir());
    u.main.update_in(u.cx, |m, w, cx| {
        m.enter_side(w, cx);
        m.side_at = Some(SideRow::Folder("C".into()));
    });
    u.keys("alt-up");
    assert_eq!(tree(&mut u), "C A B");
    // Only beside each other: inside A it is a different row.
    u.main.update(u.cx, |m, cx| m.fold_folder("A", cx));
    assert_eq!(tree(&mut u), "C A A/1 A/2 B");
    u.main.update(u.cx, |m, _| m.side_at = Some(SideRow::Folder("A/2".into())));
    u.keys("alt-up alt-up");
    assert_eq!(tree(&mut u), "C A A/2 A/1 B");
    u.main.update(u.cx, |m, _| {
        m.set.tree_order = false;
        m.build_tree();
    });
    assert_eq!(tree(&mut u), "A A/1 A/2 B C");
}

#[gpui::test]
fn leaving_out_folders(cx: &mut TestAppContext) {
    let mut u = ui(cx, &["A/a.png", "old/b.png", "C/old/c.png"]);
    u.keys("ctrl-,");
    u.tag("old/b.png", "x");
    u.main.update(u.cx, |m, cx| m.exclude(vec!["/old".into()], cx));
    u.until("left out", |m| m.indexed && !m.entries.contains_key("old/b.png"));
    assert!(u.main.read_with(u.cx, |m, _| m.entries.contains_key("C/old/c.png")));
    u.main.update(u.cx, |m, cx| m.include("/old", cx));
    u.until("back", |m| m.indexed && m.entries.contains_key("old/b.png"));
    assert_eq!(u.tags("old/b.png"), ["x"]);
    // A text file does it as well, as soon as it is saved, and stays when it is not used any more.
    let list = u.main.update(u.cx, |m, cx| m.new_list(cx)).unwrap();
    assert_eq!(list, u.root.join("loomignore.txt"));
    u.until("told of", |m| m.indexed && m.entries.contains_key("loomignore.txt") && m.open.as_ref().unwrap().project.exclude_file.as_deref() == Some("loomignore.txt"));
    assert!(u.main.read_with(u.cx, |m, _| m.entries.contains_key("old/b.png")));
    fs::write(&list, "old/\n!/old/\n").unwrap();
    u.until("left out by it", |m| m.indexed && !m.entries.contains_key("C/old/c.png"));
    assert!(u.main.read_with(u.cx, |m, _| m.entries.contains_key("old/b.png")));
    u.main.update(u.cx, |m, cx| m.exclude_by(None, cx));
    u.until("back again", |m| m.indexed && m.entries.contains_key("C/old/c.png"));
    assert!(list.is_file());
    u.main.read_with(u.cx, |m, _| m.open.as_ref().unwrap().engine.rebuild());
    u.main.update(u.cx, |m, _| m.note = Some(stores::READING.into()));
    u.until("said so", |m| m.indexed && m.note.as_deref() == Some("再読み込みが終わりました"));
}

/// Changes where the data of the whole process lies, so it runs alone: `cargo test moving_the_data -- --ignored`.
#[gpui::test]
#[ignore]
fn moving_the_data(cx: &mut TestAppContext) {
    let mut u = ui(cx, &["a.png"]);
    u.tag("a.png", "x");
    u.main.update(u.cx, |m, cx| {
        m.set.look.tint = "navy".into();
        m.save_set(cx);
    });
    let first = loom_catalog::places().unwrap().1;
    let new = u.dir.path().join("moved");
    fs::create_dir(&new).unwrap();
    u.main.update_in(u.cx, |m, w, cx| m.offer_home(&new, w, cx));
    assert!(u.main.read_with(u.cx, |m, _| matches!(m.dialogs.front(), Some(Dialog::Home { used: false, .. }))));
    u.main.update_in(u.cx, |m, w, cx| m.move_home(true, w, cx));
    u.until("moved", |m| !m.moving && m.loaded && matches!(m.dialogs.front(), Some(Dialog::Moved { .. })));
    let now = loom_catalog::places().unwrap().1;
    assert!(now.starts_with(&new) && now.join("settings.json").is_file() && first.join("settings.json").is_file());
    assert_eq!(u.tags("a.png"), ["x"]);
    assert_eq!(u.main.read_with(u.cx, |m, _| m.set.look.tint.clone()), "navy");
    // The drive is gone.
    let away = u.dir.path().join("unplugged");
    fs::rename(&new, &away).unwrap();
    u.keys("escape");
    u.main.update_in(u.cx, |m, w, cx| m.reload_settings(w, cx));
    u.keys("ctrl-,");
    assert!(u.main.read_with(u.cx, |m, _| m.homeless.is_some() && m.open.is_none() && m.setup.is_none()));
    u.main.update(u.cx, |m, cx| {
        m.set.look.tint = "rose".into();
        m.save_set(cx);
        m.save_prefs();
    });
    assert!(!new.exists() && fs::read_to_string(first.join("settings.json")).unwrap().contains("navy"));
    // It is found somewhere else.
    u.main.update_in(u.cx, |m, w, cx| m.offer_home(&away, w, cx));
    assert!(u.main.read_with(u.cx, |m, _| matches!(m.dialogs.front(), Some(Dialog::Home { used: true, .. }))), "{:?}", u.main.read_with(u.cx, |m, _| m.error.clone()));
    u.main.update_in(u.cx, |m, w, cx| m.move_home(false, w, cx));
    u.until("found", |m| !m.moving && m.loaded && m.homeless.is_none());
    assert_eq!((u.tags("a.png"), u.main.read_with(u.cx, |m, _| m.set.look.tint.clone())), (vec!["x".to_string()], "navy".into()));
    u.keys("escape");
    fs::rename(&away, u.dir.path().join("gone")).unwrap();
    u.main.update_in(u.cx, |m, w, cx| {
        m.reload_settings(w, cx);
        m.go_home(w, cx);
    });
    u.until("first place", |m| m.loaded && m.homeless.is_none());
    assert_eq!(u.tags("a.png"), ["x"]);
}

#[gpui::test]
fn explanations(cx: &mut TestAppContext) {
    use super::setup::{PAGES, Page};
    let mut u = ui(cx, &["a.png"]);
    let open = |u: &mut Ui| u.main.read_with(u.cx, |m, _| m.help_state().0);
    let at = |u: &mut Ui| u.main.read_with(u.cx, |m, _| m.help_state().2);
    // By keyboard: behind the six pages comes the first one. Enter opens and closes it, Esc closes only that.
    u.keys("ctrl-,");
    u.main.update(u.cx, |m, cx| m.turn_page(Page::Sections, cx));
    u.settle();
    u.keys("tab tab tab tab tab tab tab");
    u.press("enter");
    assert_eq!(open(&mut u), Some("columns-help"));
    u.press("enter");
    assert_eq!(open(&mut u), None);
    u.press("enter");
    u.keys("escape");
    assert!(open(&mut u).is_none() && u.main.read_with(u.cx, |m, _| m.setup_front()));
    // F1 goes through them, one at a time.
    u.keys("f1");
    let [sign, text] = at(&mut u);
    assert!(text.top() >= sign.bottom() && text.top() <= sign.bottom() + px(8.0) && text.right() <= sign.right() + px(1.0) && sign.size.width >= px(22.0), "{sign:?} {text:?}");
    u.keys("f1");
    assert_eq!(open(&mut u), Some("tile-help"));
    // A press on the sign closes it, another opens it, one elsewhere closes it.
    let on = at(&mut u)[0].center();
    u.click(on, 1);
    assert_eq!(open(&mut u), None);
    u.click(on, 1);
    assert_eq!(open(&mut u), Some("tile-help"));
    let inside = at(&mut u)[1].center();
    u.click(inside, 1);
    assert_eq!(open(&mut u), Some("tile-help"));
    u.click(point(px(5.0), px(5.0)), 1);
    assert_eq!(open(&mut u), None);
    // Resting on it opens it, leaving closes it.
    u.cx.simulate_mouse_move(on, None, Modifiers::default());
    u.settle();
    assert_eq!(open(&mut u), None);
    u.cx.executor().advance_clock(Duration::from_millis(420));
    u.settle();
    assert_eq!(open(&mut u), Some("tile-help"));
    u.cx.simulate_mouse_move(point(px(5.0), px(5.0)), None, Modifiers::default());
    u.cx.executor().advance_clock(Duration::from_millis(420));
    u.settle();
    assert_eq!(open(&mut u), None);
    // Every one of them stays in the window, in the smallest one and enlarged too.
    for (w, h, scale) in [(1440.0, 900.0, 100), (860.0, 480.0, 100), (1440.0, 900.0, 150), (1440.0, 900.0, 80)] {
        u.cx.simulate_resize(size(px(w), px(h)));
        u.main.update_in(u.cx, |m, w, cx| m.restyle(|l| l.scale = scale, w, cx));
        for (p, _) in PAGES {
            u.main.update(u.cx, |m, cx| m.turn_page(p, cx));
            u.settle();
            let all = u.main.read_with(u.cx, |m, _| m.help_state().1);
            assert!(!all.is_empty(), "{p:?}");
            for id in all {
                u.main.update(u.cx, |m, cx| m.toggle_help(id, cx));
                u.settle();
                let [sign, text] = at(&mut u);
                // Those further down have to be scrolled to first.
                if sign.bottom() < px(h) && sign.top() > px(0.0) {
                    assert!(text.left() >= px(0.0) && text.right() <= px(w) && text.top() >= px(0.0) && text.bottom() <= px(h), "{id} {w} {scale}: {text:?}");
                }
            }
        }
    }
    u.main.update_in(u.cx, |m, w, cx| m.restyle(|l| l.scale = 100, w, cx));
    // Another page: its text is gone.
    u.main.update(u.cx, |m, cx| {
        m.turn_page(Page::Look, cx);
        m.toggle_help("ground-help", cx);
    });
    u.settle();
    u.main.update(u.cx, |m, cx| m.turn_page(Page::General, cx));
    u.settle();
    u.main.update(u.cx, |_, cx| cx.notify());
    u.settle();
    assert_eq!(open(&mut u), None);
    // In the search panel: last of all places; Esc closes the text before the panel, and a click in the text neither.
    u.keys("ctrl-f shift-tab");
    assert!(u.main.read_with(u.cx, |m, _| m.finder.open));
    u.keys("enter");
    assert_eq!(open(&mut u), Some("finder-help"));
    let inside = at(&mut u)[1].center();
    u.click(inside, 1);
    assert!(open(&mut u).is_some() && u.main.read_with(u.cx, |m, _| m.finder.open));
    u.keys("escape");
    assert!(open(&mut u).is_none() && u.main.read_with(u.cx, |m, _| m.finder.open));
    u.keys("escape");
    assert!(u.main.read_with(u.cx, |m, _| !m.finder.open));
    // In a question: F1, and Esc leaves the question where it is.
    u.select(&["a.png"]);
    u.keys("ctrl-shift-e f1");
    assert_eq!(open(&mut u), Some("variable-help"));
    u.keys("escape");
    assert!(open(&mut u).is_none() && u.main.read_with(u.cx, |m, _| !m.dialogs.is_empty()));
    u.keys("escape");
    assert!(u.main.read_with(u.cx, |m, _| m.dialogs.is_empty()));
}

#[gpui::test]
fn quick_look_always_answers(cx: &mut TestAppContext) {
    let mut u = ui(cx, &["D/x.png", "a.png", "b.png", "c.png"]);
    let shown = |u: &mut Ui| u.main.read_with(u.cx, |m, _| m.quick.is_open());
    // From wherever the keyboard was before the click on the file.
    for before in ["tab", "shift-tab", "ctrl-f", "escape"] {
        u.keys(before);
        let at = u.row(0, "b.png");
        u.click(at, 1);
        u.keys("space");
        assert!(shown(&mut u), "after {before}");
        u.keys("space");
        assert!(!shown(&mut u), "after {before}");
    }
    // One of two is deleted elsewhere: the other one is still selected.
    u.select(&["a.png", "b.png"]);
    fs::remove_file(u.root.join("a.png")).unwrap();
    u.listed(&["D", "b.png", "c.png"]);
    assert_eq!(u.main.read_with(u.cx, |m, _| m.selection()), ["b.png"]);
    u.keys("space");
    assert!(shown(&mut u));
    u.keys("escape");
    u.select(&["D"]);
    // Nothing that could be shown: it says so.
    u.keys("space");
    assert!(!shown(&mut u) && u.main.read_with(u.cx, |m, _| m.note.is_some()));
}

#[gpui::test]
fn root_and_programs_on_the_shelf(cx: &mut TestAppContext) {
    let mut u = ui(cx, &["A/B/a.png", "in.exe"]);
    let far = u.dir.path().join("Far");
    let root = u.root.clone();
    for n in ["Tool X.exe", "s.LNK", "no.txt"] {
        put(&far.join(n), "x");
    }
    let on = |u: &mut Ui| u.main.read_with(u.cx, |m, _| m.shelves.tabs.iter().flat_map(|t| &t.items).map(|i| m.shelf_label(i)).collect::<Vec<_>>());
    let shelf = |u: &mut Ui| u.main.read_with(u.cx, |m, _| point(m.shelf_left() + px(500.0), px(85.0)));
    let up = |u: &mut Ui, at| {
        u.cx.simulate_mouse_up(at, MouseButton::Left, Modifiers::default());
        u.settle();
    };
    // The top of the tree. Nothing but the shelf takes it, and it never leaves the window.
    let row = u.main.read_with(u.cx, |m, _| m.side_list.bounds_for_item(m.side.iter().position(|r| *r == SideRow::Folder(String::new())).unwrap()).unwrap().center());
    let to = u.row(0, "A");
    u.drag(row, to, Modifiers::default());
    assert!(u.main.read_with(u.cx, |m, _| m.carry.is_some() && m.aim().unwrap().no.is_some()));
    u.cx.simulate_mouse_move(point(px(-50.0), px(100.0)), MouseButton::Left, Modifiers::default());
    assert!(u.main.read_with(u.cx, |m, _| m.carry.is_some()));
    let to = shelf(&mut u);
    u.cx.simulate_mouse_move(to, MouseButton::Left, Modifiers::default());
    u.settle();
    up(&mut u, to);
    assert_eq!(on(&mut u), ["Proj"]);
    assert!(root.join("A/B/a.png").exists());
    // The parts of the path.
    u.go("A/B");
    let bar = u.main.read_with(u.cx, |m, _| m.pane_at[0].get().origin);
    let mut found = vec![];
    for x in (0..400).step_by(4) {
        let at = bar + point(px(x as f32), px(-18.0));
        u.cx.simulate_mouse_down(at, MouseButton::Left, Modifiers::default());
        if let Some((_, r)) = u.main.update(u.cx, |m, _| m.link_press.take()) {
            if !found.iter().any(|(f, _)| *f == r) {
                found.push((r, at));
            }
        }
        // Let go elsewhere: no click.
        u.cx.simulate_mouse_up(to, MouseButton::Left, Modifiers::default());
    }
    assert_eq!(found.iter().map(|f| f.0.as_str()).collect::<Vec<_>>(), ["", "A", "A/B"]);
    u.drag(found[1].1, to, Modifiers::default());
    up(&mut u, to);
    assert_eq!(on(&mut u), ["Proj", "A"]);
    // By the right button, and only once.
    u.main.update_in(u.cx, |m, w, cx| m.open_context(context::On::Tree, vec![String::new()], point(px(100.0), px(300.0)), w, cx));
    assert!(u.main.read_with(u.cx, |m, _| m.context_ids().contains(&("shelf".into(), true))));
    u.keys("escape");
    u.main.update(u.cx, |m, cx| m.add_to_shelf(&["".into()], None, usize::MAX, cx));
    assert_eq!(on(&mut u).len(), 2);
    // Programs from the Explorer; nothing else from there.
    for (n, len) in [("no.txt", 2), ("Tool X.exe", 3), ("s.LNK", 4)] {
        let paths = ExternalPaths([far.join(n)].into_iter().collect());
        for e in [FileDropEvent::Entered { position: to, paths }, FileDropEvent::Pending { position: to }, FileDropEvent::Submit { position: to }] {
            u.cx.simulate_event(e);
            u.settle();
        }
        assert_eq!(on(&mut u).len(), len, "{n}");
    }
    assert_eq!(on(&mut u), ["Proj", "A", "Tool X", "s"]);
    assert!(far.join("Tool X.exe").exists() && u.main.read_with(u.cx, |m, _| m.launched.is_empty()));
    let (tab, exe) = u.main.read_with(u.cx, |m, _| (m.shelf_tab().unwrap(), m.shelves.tabs[0].items[2].place.path.clone()));
    let open = |u: &mut Ui, p: &str| {
        u.main.update_in(u.cx, |m, w, cx| m.open_shelved(tab, p.into(), w, cx));
        u.settle();
    };
    open(&mut u, &exe);
    assert_eq!(u.main.update(u.cx, |m, _| m.launched.pop().unwrap()), (far.join("Tool X.exe"), crate::launch::How::Default));
    open(&mut u, loom_catalog::ROOT);
    assert_eq!(u.main.read_with(u.cx, |m, _| m.tabs.cur().p.folder.clone()), "");
    let ids = |u: &mut Ui, p: &str| {
        u.main.update_in(u.cx, |m, w, cx| m.open_context(context::On::Shelf(tab), vec![p.into()], point(px(100.0), px(100.0)), w, cx));
        u.main.read_with(u.cx, |m, _| m.context_ids().into_iter().map(|r| r.0).filter(|r| r != "-").collect::<Vec<_>>().join(" "))
    };
    assert_eq!(ids(&mut u, &exe), "label bar-here gap-here unshelve open copy-path reveal windows");
    assert_eq!(ids(&mut u, loom_catalog::ROOT), "label bar-here gap-here unshelve open open-tab paste copy-path copy-var reveal windows");
    u.keys("escape");
    // Gone, and shown as such.
    fs::remove_file(far.join("Tool X.exe")).unwrap();
    u.main.update(u.cx, |m, cx| {
        m.forget_programs();
        cx.notify();
    });
    u.until("lost", |m| m.trouble(&exe) == Some(places::Trouble::Gone));
    open(&mut u, &exe);
    assert!(u.main.read_with(u.cx, |m, _| m.launched.is_empty() && matches!(m.dialogs.front(), Some(Dialog::Lost { .. }))));
    u.keys("escape");
    u.main.update(u.cx, |m, cx| m.repoint(super::dialog::Link::Shelf(tab), &exe, &far.join("s2.lnk"), cx));
    assert_eq!(on(&mut u), ["Proj", "A", "s2", "s"]);
    // A name of its own, and off again.
    u.main.update_in(u.cx, |m, w, cx| m.start_naming(SideRow::ShelfItem(tab, loom_catalog::ROOT.into()), w, cx));
    u.cx.simulate_input("根");
    u.keys("enter");
    assert_eq!(on(&mut u)[0], "根");
    u.main.update(u.cx, |m, cx| m.unshelve(tab, loom_catalog::ROOT, cx));
    assert_eq!(on(&mut u).len(), 3);
}

#[gpui::test]
fn files_open_with_their_programs(cx: &mut TestAppContext) {
    use crate::launch::How;
    let names: Vec<String> = (0..7).map(|i| format!("A/n{i}.hip")).collect();
    let mut all = vec!["A/pic.png", "A/m.fbx", "A/g.glb", "A/Sub/x.txt"];
    all.extend(names.iter().map(String::as_str));
    let mut u = ui(cx, &all);
    let root = u.root.clone();
    let took = |u: &mut Ui| u.main.update(u.cx, |m, _| std::mem::take(&mut m.launched)).into_iter().map(|(p, h)| (p.strip_prefix(&root).unwrap().to_string_lossy().replace('\\', "/"), h)).collect::<Vec<_>>();
    let looking = |u: &mut Ui| u.main.read_with(u.cx, |m, _| m.quick.is_open());
    u.go("A");
    u.until("listed", |m| m.items().len() == 11);
    let twice = |u: &mut Ui, rel: &str| {
        let at = u.row(0, rel);
        for n in 1..=3 {
            u.cx.simulate_event(MouseDownEvent { button: MouseButton::Left, position: at, modifiers: Modifiers::default(), click_count: n, first_mouse: false });
            u.cx.simulate_event(MouseUpEvent { button: MouseButton::Left, position: at, modifiers: Modifiers::default(), click_count: n });
            u.settle();
        }
    };
    // A third click too many starts nothing more, and does not close what has just opened.
    twice(&mut u, "A/g.glb");
    assert_eq!((took(&mut u), looking(&mut u)), (vec![("A/g.glb".into(), How::Default)], false));
    twice(&mut u, "A/pic.png");
    assert!(looking(&mut u) && took(&mut u).is_empty());
    u.keys("enter");
    assert!(looking(&mut u) && took(&mut u).is_empty());
    u.keys("escape");
    assert!(!looking(&mut u));
    // Filters have no say in it.
    u.main.update(u.cx, |m, cx| m.change_exts(|own| crate::filter::give_ext(own, 1, "glb"), cx));
    u.select(&["A/g.glb"]);
    u.keys("enter");
    assert_eq!((took(&mut u).len(), looking(&mut u)), (1, false));
    u.cx.simulate_event(KeyDownEvent { keystroke: Keystroke::parse("enter").unwrap(), is_held: true, prefer_character_input: false });
    u.settle();
    assert!(took(&mut u).is_empty());
    // Several.
    u.select(&["A/pic.png", "A/m.fbx"]);
    u.keys("enter");
    assert!(took(&mut u).is_empty() && u.main.read_with(u.cx, |m, _| m.quick.is_open()));
    u.keys("space");
    let five: Vec<&str> = names[..5].iter().map(String::as_str).collect();
    u.select(&five);
    u.keys("enter");
    assert_eq!(took(&mut u).len(), 5);
    let seven: Vec<&str> = names.iter().map(String::as_str).collect();
    u.select(&seven);
    u.keys("enter");
    assert!(took(&mut u).is_empty() && u.main.read_with(u.cx, |m, _| matches!(m.dialogs.front(), Some(Dialog::Many { .. }))));
    u.keys("escape");
    assert!(took(&mut u).is_empty());
    u.keys("enter enter");
    assert_eq!(took(&mut u).len(), 7);
    // From the right button: Windows is asked, and the menu waits.
    let at = u.row(0, "A/pic.png");
    let ids = u.right_click(at);
    assert!(ids.contains(&"open-with".to_string()));
    let pick = |u: &mut Ui, id: &str| {
        let i = u.main.read_with(u.cx, |m, _| m.context_ids().iter().position(|r| r.0 == id).unwrap());
        u.main.update_in(u.cx, |m, w, cx| m.choose(i, w, cx));
        u.settle();
    };
    pick(&mut u, "open-with");
    assert_eq!(u.main.read_with(u.cx, |m, _| m.context_ids().into_iter().map(|r| r.0).collect::<Vec<_>>()), ["with:0", "with:1", "-", "with-ask"]);
    pick(&mut u, "with:1");
    assert!(matches!(&took(&mut u)[..], [(p, How::With(a))] if p == "A/pic.png" && a.name == "B"));
    u.right_click(at);
    pick(&mut u, "open-with");
    pick(&mut u, "with-ask");
    assert_eq!(took(&mut u), [("A/pic.png".into(), How::Ask)]);
    // The same from the shelf, without touching the list; and where it lies.
    u.main.update(u.cx, |m, cx| m.add_to_shelf(&["A/g.glb".into(), "A/pic.png".into()], None, usize::MAX, cx));
    u.go("");
    let tab = u.main.read_with(u.cx, |m, _| m.shelf_tab().unwrap());
    u.main.update_in(u.cx, |m, w, cx| m.open_shelved(tab, "A/g.glb".into(), w, cx));
    assert_eq!(took(&mut u).len(), 1);
    u.main.update_in(u.cx, |m, w, cx| m.open_shelved(tab, "A/pic.png".into(), w, cx));
    u.settle();
    assert!(looking(&mut u));
    u.keys("right escape");
    assert!(u.main.read_with(u.cx, |m, _| !m.quick.is_open() && m.tabs.cur().p.folder.is_empty() && m.tabs.cur().selected.is_empty()));
    u.main.update_in(u.cx, |m, w, cx| m.open_context(super::context::On::Shelf(tab), vec!["A/pic.png".into()], point(px(100.0), px(100.0)), w, cx));
    pick(&mut u, "goto");
    assert_eq!(u.main.read_with(u.cx, |m, _| (m.tabs.cur().p.folder.clone(), m.tabs.cur().anchor.clone())), ("A".into(), Some("A/pic.png".into())));
}

#[gpui::test]
fn extensions_of_filters(cx: &mut TestAppContext) {
    use super::setup::Page;
    let mut u = ui(cx, &["A/a.glb", "A/b.fbx", "A/c.png", "A/d.txt"]);
    u.go("A");
    u.main.update(u.cx, |m, cx| {
        m.tabs.cur_mut().filter.kinds = 1;
        m.tabs.cur_mut().filters_open = true;
        m.refilter(cx);
    });
    u.listed(&["A/b.fbx"]);
    // Typed in the settings: the open list, its counts and nothing else change at once.
    u.keys("ctrl-,");
    u.main.update_in(u.cx, |m, w, cx| {
        m.turn_page(Page::General, cx);
        let x = m.setup.as_mut().unwrap();
        x.ext_for = Some(0);
        let f = x.ext.read(cx).focus.clone();
        w.focus(&f, cx);
    });
    u.settle();
    u.cx.simulate_input("*.GLB, c d?");
    u.keys("enter");
    assert!(u.main.read_with(u.cx, |m, _| m.set.kinds.is_empty()));
    u.keys("ctrl-a backspace");
    u.cx.simulate_input("*.GLB .txt png");
    u.keys("enter");
    u.listed(&["A/a.glb", "A/b.fbx", "A/c.png", "A/d.txt"]);
    assert_eq!(u.main.read_with(u.cx, |m, _| m.tabs.cur().kinds), [4, 0, 0, 0, 0]);
    // Only what there was a picture of before is tried now.
    assert!(u.main.read_with(u.cx, |m, _| m.entries["A/a.glb"].thumb == ThumbState::None && m.entries["A/a.glb"].kind == Kind::Other && m.entries["A/c.png"].kind == Kind::Image));
    // What is kept: the whole list of the filter that changed.
    assert_eq!(u.main.read_with(u.cx, |m, _| m.set.kinds["mesh"].clone()), ["fbx", "obj", "bgeo", "bgeo.sc", "geo", "glb", "txt", "png"]);
    u.main.update(u.cx, |m, cx| m.change_exts(|own| crate::filter::first_exts(own, 1), cx));
    u.listed(&["A/a.glb", "A/b.fbx", "A/d.txt"]);
    u.main.update(u.cx, |m, cx| m.change_exts(|own| crate::filter::first_exts(own, 0), cx));
    u.listed(&["A/b.fbx"]);
}

#[gpui::test]
fn columns_in_the_settings(cx: &mut TestAppContext) {
    use loom_catalog::Seen;
    let mut u = ui(cx, &["A/a.png", "B/b.fbx"]);
    let now = |u: &mut Ui| u.main.read_with(u.cx, |m, _| m.columns_in(&m.tabs.cur().p).join(" "));
    // B has columns of its own; everything else follows the settings, also what is open.
    u.go("B");
    u.main.update(u.cx, |m, cx| m.turn_column("size", cx));
    u.go("A");
    u.main.update(u.cx, |m, cx| {
        m.change_list("path", 0, cx);
        m.change_list("size", -1, cx);
        // It cannot be taken out, nor past the end.
        m.change_list("name", 0, cx);
        m.change_list("name", -1, cx);
    });
    assert_eq!(now(&mut u), "name size time kind path");
    u.go("B");
    assert_eq!(now(&mut u), "name time kind");
    // Dragged by the mouse, given up with Esc, moved with the keyboard; the tick stays as it is.
    {
        use super::setup::{Order, Page};
        u.keys("ctrl-,");
        u.main.update(u.cx, |m, cx| m.turn_page(Page::Sections, cx));
        u.settle();
        let list = |u: &mut Ui| u.main.read_with(u.cx, |m, _| super::memory::all_columns(&m.set.list));
        let before = list(&mut u);
        let row = |u: &mut Ui, i: usize| u.main.read_with(u.cx, |m, _| m.row_places(Order::Columns)[i]);
        assert_eq!(row(&mut u, 1).top() - row(&mut u, 0).top(), px(32.0));
        for (to, esc) in [(row(&mut u, 0).origin, true), (row(&mut u, 0).origin, false)] {
            let from = row(&mut u, 2).center();
            u.cx.simulate_mouse_down(from, MouseButton::Left, Modifiers::default());
            for p in [from - point(px(0.0), px(6.0)), to + point(px(20.0), px(3.0))] {
                u.cx.simulate_mouse_move(p, MouseButton::Left, Modifiers::default());
                u.settle();
            }
            if esc {
                u.keys("escape");
            }
            u.drop(to + point(px(20.0), px(3.0)));
            let mut v = before.clone();
            if !esc {
                let x = v.remove(2);
                v.insert(0, x);
            }
            assert_eq!(list(&mut u), v);
        }
        // Let go where it was: nothing at all. The press gave it the keyboard.
        let at = row(&mut u, 0).center();
        u.cx.simulate_mouse_down(at, MouseButton::Left, Modifiers::default());
        u.cx.simulate_mouse_move(at + point(px(0.0), px(8.0)), MouseButton::Left, Modifiers::default());
        u.drop(at);
        u.keys("alt-down alt-down");
        assert_eq!(list(&mut u), before);
        u.press("space");
        assert_ne!(list(&mut u), before);
        u.press("space");
        // The same for the parts of the side bar.
        let parts = |u: &mut Ui| u.main.read_with(u.cx, |m, _| m.sections());
        let old = parts(&mut u);
        u.main.update(u.cx, |m, cx| m.put_row(Order::Sections, old[0].key(), 2, cx));
        assert_eq!(parts(&mut u)[..2], [old[1], old[0]]);
        u.keys("ctrl-w");
        u.main.update(u.cx, |m, cx| m.order_list("size", 1, cx));
        u.go("B");
    }
    // The same for all: what is seen now, and the settings then change it everywhere, as the heads do.
    u.main.update(u.cx, |m, cx| m.turn_memory(Seen::Columns, cx));
    u.go("A");
    assert_eq!(now(&mut u), "name time kind");
    u.main.update(u.cx, |m, cx| m.change_list("dims", 0, cx));
    assert_eq!(now(&mut u), "name time kind dims");
    u.main.update(u.cx, |m, cx| m.place_column("dims", Some("name"), cx));
    u.go("B");
    assert_eq!(now(&mut u), "dims name time kind");
    assert_eq!(u.main.read_with(u.cx, |m, _| super::memory::all_columns(&m.set.list).into_iter().filter(|c| c.1).map(|c| c.0).collect::<Vec<_>>()), ["dims", "name", "time", "kind"]);
    // On their own again: B still has what it had.
    u.main.update(u.cx, |m, cx| {
        m.turn_memory(Seen::Columns, cx);
        m.reset_list(cx);
    });
    assert_eq!(now(&mut u), "name time kind");
    u.go("A");
    assert_eq!(now(&mut u), "name time size kind");
    // Tiles are drawn with each of the lines.
    u.keys("ctrl-1");
    for (id, _) in super::memory::TILE_LINES {
        u.main.update(u.cx, |m, cx| {
            m.set.list.tile = id.into();
            cx.notify();
        });
        u.settle();
        assert_eq!(u.main.read_with(u.cx, |m, _| m.tile_line()), id);
    }
}

impl Ui<'_> {
    /// The names in the menu, without lines and what is always there.
    fn shown(&mut self, on: context::On, rels: &[&str]) -> String {
        self.menu_on(on, rels);
        let v = self.menu().into_iter().map(|r| r.0).filter(|r| r != "-").collect::<Vec<_>>().join(" ");
        self.keys("escape");
        v
    }
}

#[gpui::test]
fn a_menu_for_each_place(cx: &mut TestAppContext) {
    use context::On;
    let mut u = ui(cx, &["D/x.txt", "D/y.zip", "E/z.txt", "a.txt", "b.zip"]);
    let icons = "cut copy rename delete ";
    assert_eq!(u.shown(On::Items, &["a.txt"]), format!("{icons}open quick open-with tag favorite shelf collect copy-path copy-var into-new zip reveal more properties"));
    assert_eq!(u.shown(On::Items, &["b.zip"]), format!("{icons}open quick open-with tag favorite shelf collect copy-path copy-var into-new zip unpack unpack-here reveal more properties"));
    assert_eq!(u.shown(On::Items, &["D"]), format!("{icons}open open-tab open-split new-folder paste find-here favorite shelf color copy-path copy-var into-new zip reveal more properties"));
    assert_eq!(u.shown(On::Items, &["a.txt", "D"]), format!("{icons}open tag shelf collect copy-path copy-var into-new zip reveal more properties"));
    // The project itself has no star.
    assert_eq!(u.shown(On::Blank, &[]), "new-folder paste undo redo view sort refresh select-all copy-path copy-var reveal more properties");
    assert_eq!(u.shown(On::Tree, &["D"]), "open-tab open-split favorite shelf color new-folder paste rename copy-path copy-var reveal more properties");
    assert_eq!(u.shown(On::Tag, &["rock"]), "tag-filter tag-name");
    // Two panes.
    u.main.update(u.cx, |m, cx| m.split(false, cx));
    u.settle();
    assert_eq!(u.shown(On::Items, &["a.txt"]), format!("{icons}open quick open-with tag favorite shelf collect copy-path copy-var to-copy to-move into-new zip reveal more properties"));
    // Found: where it lies counts, and several things count more than that.
    u.keys("ctrl-k");
    u.cx.simulate_input("x.t");
    u.listed(&["D/x.txt"]);
    assert_eq!(u.shown(On::Items, &["D/x.txt"]), format!("{icons}open quick open-with goto goto-tab tag favorite shelf collect copy-path copy-var to-copy to-move reveal more properties"));
    assert!(!u.shown(On::Items, &["D/x.txt", "D/y.zip"]).contains("goto"));
}

#[gpui::test]
fn to_other_places(cx: &mut TestAppContext) {
    let mut u = ui(cx, &["D/x.txt", "E/z.txt", "a.txt", "b.txt"]);
    u.select(&["a.txt"]);
    u.keys("alt-c");
    assert!(u.note().contains("ペイン"));
    // The other pane shows D.
    u.main.update(u.cx, |m, cx| m.open_beside_pane("D".into(), cx));
    u.settle();
    u.main.update(u.cx, |m, cx| m.activate(0, cx));
    u.settle();
    u.select(&["a.txt"]);
    u.keys("alt-c");
    u.until("copied", |m| !m.busy() && m.entries.contains_key("D/a.txt"));
    assert!(u.root.join("a.txt").exists());
    u.keys("ctrl-z");
    u.until("undone", |m| !m.busy() && !m.entries.contains_key("D/a.txt"));
    // Tags go along.
    u.main.update_in(u.cx, |m, w, cx| {
        let e: Vec<Entry> = m.entries.values().filter(|e| e.rel == "b.txt").cloned().collect();
        let r = m.marks.add_tag(&e, "rock");
        m.marked(r, cx);
        w.focus(&m.focus, cx);
    });
    u.select(&["b.txt"]);
    u.keys("alt-m");
    u.until("moved", |m| !m.busy() && m.entries.contains_key("D/b.txt"));
    assert!(!u.root.join("b.txt").exists());
    assert_eq!(u.tags("D/b.txt"), ["rock"]);
    u.keys("ctrl-z");
    u.until("back", |m| !m.busy() && m.entries.contains_key("b.txt"));
    assert_eq!(u.tags("b.txt"), ["rock"]);
    // Into a new folder: one step to undo, and its name can be typed at once.
    u.menu_on(context::On::Items, &["a.txt", "b.txt"]);
    u.pick("into-new");
    u.until("box", |m| m.files.renaming.is_some());
    assert!(u.root.join("新しいフォルダー/a.txt").exists() && u.root.join("新しいフォルダー/b.txt").exists());
    u.keys("escape ctrl-z");
    u.until("together", |m| !m.busy() && m.entries.contains_key("b.txt"));
    assert!(u.root.join("a.txt").exists() && !u.root.join("新しいフォルダー").exists());
    // From outside: only into the project.
    let away = tempfile::tempdir().unwrap();
    fs::write(away.path().join("o.txt"), "o").unwrap();
    let (from, root) = (away.path().join("o.txt"), u.root.clone());
    u.main.update(u.cx, |m, cx| m.copy_in(vec![from.clone()], away.path(), cx));
    assert!(u.main.update(u.cx, |m, _| m.error.take()).is_some());
    u.main.update(u.cx, |m, cx| m.copy_in(vec![from.clone()], &root.join("E"), cx));
    u.until("copied in", |m| !m.busy() && m.entries.contains_key("E/o.txt"));
    assert!(from.exists());
}

#[gpui::test]
fn entries_of_windows(cx: &mut TestAppContext) {
    use crate::menu::Scene;
    let mut u = ui(cx, &["a.txt"]);
    let ids = |u: &mut Ui| u.menu().into_iter().map(|r| r.0).collect::<Vec<_>>().join(" ");
    u.menu_on(context::On::Items, &["a.txt"]);
    // Nobody is asked before the list is opened.
    assert!(u.main.read_with(u.cx, |m, _| m.context.as_ref().unwrap().win.is_none()));
    u.pick("more");
    let t = std::time::Instant::now();
    while !ids(&mut u).contains("winrow") && t.elapsed().as_secs() < 5 {
        std::thread::sleep(std::time::Duration::from_millis(5));
        u.settle();
    }
    assert_eq!(ids(&mut u), "winrow:2 winsub:3 - windows");
    // Pinned with a key; then it is in the first list, and there from the beginning.
    u.keys("down p");
    assert_eq!(u.main.read_with(u.cx, |m, _| m.menu_set.set(Scene::File).has("win:git_shell|Git")), true);
    assert!(!u.main.read_with(u.cx, |m, _| m.menu_set.set(Scene::Folder).has("win:git_shell|Git")));
    u.keys("left");
    assert!(ids(&mut u).contains("reveal win:git_shell|Git more"));
    u.keys("escape");
    u.menu_on(context::On::Items, &["a.txt"]);
    u.pick("win:git_shell|Git");
    let t = std::time::Instant::now();
    while u.main.read_with(u.cx, |m, _| m.error.is_none()) && t.elapsed().as_secs() < 5 {
        std::thread::sleep(std::time::Duration::from_millis(5));
        u.settle();
    }
    // What the stand-in was asked for.
    assert!(u.main.update(u.cx, |m, _| m.error.take()).unwrap().contains(r#"Find("git_shell", ["Git"])"#));
}

#[gpui::test]
fn settings_of_two_windows(cx: &mut TestAppContext) {
    use crate::menu::{Menu, Scene};
    use crate::settings::Settings;
    let u = ui(cx, &["a.txt"]);
    let mine = loom_catalog::config_dir().unwrap();
    assert!(mine.starts_with(u.dir.path()));
    let gone = |m: &Menu, s: Scene, id: &str| m.hidden(s).contains(&id.to_string());
    // As at the start of the app.
    u.main.update(u.cx, |m, _| m.set = Settings::load().0);
    // The other one changes something else, and this one has not seen it yet.
    let (mut menu, mut set) = (Menu::load().0, Settings::load().0);
    menu.set_mut(Scene::File).drop_all("zip");
    menu.save().unwrap();
    set.tree_order = !set.tree_order;
    set.save().unwrap();
    u.main.update(u.cx, |m, cx| {
        m.menu_changed(|m| m.set_mut(Scene::Folder).drop_all("color"), cx);
        m.set.hidden = true;
        m.save_set(cx);
        assert!(m.error.is_none());
        assert_eq!(m.set.tree_order, set.tree_order);
    });
    let (now, all) = (Menu::load().0, Settings::load().0);
    assert!(gone(&now, Scene::File, "zip") && gone(&now, Scene::Folder, "color") && !gone(&now, Scene::Folder, "zip"));
    assert!(all.hidden && all.tree_order == set.tree_order);
    // The same list: seen as soon as one turns to this window.
    let mut menu = now;
    menu.set_mut(Scene::File).drop_all("copy-path");
    menu.save().unwrap();
    u.main.update_in(u.cx, |m, w, cx| {
        m.take_settings(w, cx);
        m.menu_changed(|m| m.set_mut(Scene::File).drop_all("reveal"), cx);
    });
    let now = Menu::load().0;
    assert!(["zip", "copy-path", "reveal"].iter().all(|x| gone(&now, Scene::File, x)));
    // Nothing is left beside the files.
    assert!(fs::read_dir(mine).unwrap().flatten().all(|e| { let n = e.file_name(); let n = n.to_string_lossy(); !n.ends_with(".tmp") && !n.ends_with(".lock") }));
}

#[gpui::test]
fn menus_in_the_settings(cx: &mut TestAppContext) {
    use crate::menu::{Item, Part, Scene};
    let mut u = ui(cx, &["D/x.txt", "a.txt"]);
    u.main.update_in(u.cx, |m, w, cx| m.edit_menus(Scene::Folder, w, cx));
    let set = |u: &mut Ui| u.main.read_with(u.cx, |m, _| m.menu_set.set(Scene::Folder).clone());
    assert!(u.main.read_with(u.cx, |m, _| m.setup.as_ref().unwrap().menus.scene == Scene::Folder));
    let first = set(&mut u);
    // The keyboard: behind six pages, seven menus and the explanation come the icons, then the list.
    u.keys(&"tab ".repeat(2 + 6 + 7 + 1).trim_end().to_string());
    let n = u.main.read_with(u.cx, |m, _| m.menu_set.set(Scene::Folder).icons.clone());
    u.press("alt-right");
    let after = set(&mut u);
    assert_ne!(after, first, "{n:?}");
    u.main.update(u.cx, |m, cx| m.menu_changed(|s| s.reset(Scene::Folder), cx));
    assert_eq!(set(&mut u), first);
    // Out and in again, and into a group.
    let has = |u: &mut Ui, i: &str| set(u).has(i);
    u.main.update(u.cx, |m, cx| m.menu_changed(|s| { let x = s.set_mut(Scene::Folder); x.drop_all("zip"); }, cx));
    assert!(!has(&mut u, "zip") && u.main.read_with(u.cx, |m, _| m.menu_set.hidden(Scene::Folder).contains(&"zip".to_string())));
    u.main.update(u.cx, |m, cx| m.menu_changed(|s| {
        s.show(Scene::Folder, "zip");
        let x = s.set_mut(Scene::Folder);
        x.put(Part::Items, 0, Item::Group { group: "まとめ".into(), items: vec![] });
        let from = x.len(Part::Items) - 1;
        x.shift((Part::Items, from), (Part::Group(0), usize::MAX));
    }, cx));
    assert!(has(&mut u, "zip"));
    u.keys("escape escape");
    u.main.update(u.cx, |m, cx| m.close_setup(cx));
    u.settle();
    u.menu_on(context::On::Items, &["D"]);
    assert!(u.menu().iter().any(|r| r.0 == "group:0"));
    u.pick("group:0");
    assert_eq!(u.menu(), [("zip".to_string(), true)]);
    u.keys("left escape");
    assert!(u.main.read_with(u.cx, |m, _| m.context.is_none()));
}

/// What the windows of models show: file, models around it, message, note.
fn shown(u: &mut Ui) -> Vec<(String, Vec<String>, Option<String>, Option<String>)> {
    let w = u.main.read_with(u.cx, |m, _| m.models.clone());
    w.iter().filter_map(|h| h.read_with(u.cx, |w, _| (w.item.rel.clone(), w.list.clone(), w.says().0, w.says().1)).ok()).collect()
}

fn press_there(u: &mut Ui, k: &str) {
    let h = u.main.read_with(u.cx, |m, _| m.models[0]);
    let mut c = VisualTestContext::from_window(h.into(), u.cx);
    c.simulate_keystrokes(k);
    u.settle();
}

fn done(u: &mut Ui) {
    let h = u.main.read_with(u.cx, |m, _| m.models[0]);
    h.update(u.cx, |w, _, _| w.loaded(loom_viewer::Info { triangles: 12, size: Some([1.0, 2.0, 3.0]), ..Default::default() })).unwrap();
    u.settle();
}

#[gpui::test]
fn models_have_a_window(cx: &mut TestAppContext) {
    let mut u = ui(cx, &["A/a.fbx", "A/b.png", "A/c.obj", "A/d.txt", "A/e.fbx", "z.fbx"]);
    u.go("A");
    u.until("listed", |m| m.items().len() == 5);
    let models = ["A/a.fbx", "A/c.obj", "A/e.fbx"].map(String::from).to_vec();
    // Many clicks in a row: one window.
    let at = u.row(0, "A/a.fbx");
    for n in 1..=4 {
        u.cx.simulate_event(MouseDownEvent { button: MouseButton::Left, position: at, modifiers: Modifiers::default(), click_count: n, first_mouse: false });
        u.cx.simulate_event(MouseUpEvent { button: MouseButton::Left, position: at, modifiers: Modifiers::default(), click_count: n });
    }
    u.settle();
    assert_eq!(shown(&mut u), [("A/a.fbx".into(), models.clone(), Some("Waiting".into()), None)]);
    assert!(!u.main.read_with(u.cx, |m, _| m.quick.is_open()));
    done(&mut u);
    assert_eq!(shown(&mut u)[0].2, None);
    // To the next models, and no further; the list goes along.
    press_there(&mut u, "left");
    assert_eq!(shown(&mut u)[0].0, "A/a.fbx");
    press_there(&mut u, "right");
    assert_eq!((shown(&mut u)[0].0.as_str(), u.main.read_with(u.cx, |m, _| m.selection())), ("A/c.obj", vec!["A/c.obj".to_string()]));
    press_there(&mut u, "right right right");
    assert_eq!(shown(&mut u)[0].0, "A/e.fbx");
    // The list shows something else by now: it is left alone.
    u.go("");
    u.until("top", |m| m.items().contains(&"z.fbx".to_string()));
    u.select(&["z.fbx"]);
    press_there(&mut u, "left");
    assert_eq!((shown(&mut u)[0].0.as_str(), u.main.read_with(u.cx, |m, _| m.selection())), ("A/c.obj", vec!["z.fbx".to_string()]));
    // Enter in the list, and Enter in the quick look, which goes away; the same window takes them.
    u.keys("enter");
    assert_eq!(shown(&mut u), [("z.fbx".into(), vec!["z.fbx".into()], Some("Waiting".into()), None)]);
    u.go("A");
    u.until("listed", |m| m.items().len() == 5);
    u.select(&["A/a.fbx"]);
    u.keys("space");
    assert!(u.main.read_with(u.cx, |m, _| m.quick.is_open()) && shown(&mut u)[0].0 == "z.fbx");
    u.cx.simulate_event(KeyDownEvent { keystroke: Keystroke::parse("enter").unwrap(), is_held: true, prefer_character_input: false });
    u.settle();
    assert!(u.main.read_with(u.cx, |m, _| m.quick.is_open()));
    u.keys("enter");
    assert!(!u.main.read_with(u.cx, |m, _| m.quick.is_open()));
    assert_eq!(shown(&mut u), [("A/a.fbx".into(), models.clone(), Some("Waiting".into()), None)]);
    // Escape closes the help first, then the window; the next one is a new window with the place of the old.
    press_there(&mut u, "f1 escape");
    assert_eq!(shown(&mut u).len(), 1);
    press_there(&mut u, "escape");
    assert!(shown(&mut u).is_empty());
    assert!(u.main.read_with(u.cx, |m, _| m.layout.model.is_none_or(|w| w.width >= 300.0)));
    u.select(&["A/e.fbx"]);
    u.keys("enter");
    assert_eq!(shown(&mut u)[0].0, "A/e.fbx");
    // It goes with the project.
    u.main.update(u.cx, |m, cx| m.close_models(cx));
    u.settle();
    assert!(shown(&mut u).is_empty() && u.cx.windows().len() == 1);
}

#[gpui::test]
fn models_follow_the_disk(cx: &mut TestAppContext) {
    let mut u = ui(cx, &["a.fbx", "b.fbx"]);
    u.select(&["a.fbx"]);
    u.keys("enter");
    done(&mut u);
    let key = |u: &mut Ui| u.main.read_with(u.cx, |m, _| m.entries["a.fbx"].key);
    let saved = |u: &mut Ui, s: &str| {
        let old = key(u);
        fs::write(u.root.join("a.fbx"), s).unwrap();
        u.until("saved", |m| m.entries["a.fbx"].key != old);
    };
    saved(&mut u, "longer than before");
    assert_eq!((shown(&mut u)[0].2.clone(), shown(&mut u)[0].3.clone()), (None, Some("again".into())));
    done(&mut u);
    assert_eq!(shown(&mut u)[0].3, None);
    // What could not be read again leaves the one before.
    saved(&mut u, "half");
    let h = u.main.read_with(u.cx, |m, _| m.models[0]);
    h.update(u.cx, |w, _, _| w.failed("x")).unwrap();
    assert_eq!((shown(&mut u)[0].2.clone(), shown(&mut u)[0].3.clone()), (None, Some("読み直せません: x".into())));
    fs::remove_file(u.root.join("a.fbx")).unwrap();
    u.until("gone", |m| !m.entries.contains_key("a.fbx"));
    assert!(shown(&mut u)[0].3.as_ref().unwrap().contains("見つかりません"));
    // The one that is there is found from the one that is not.
    press_there(&mut u, "right");
    assert_eq!((shown(&mut u)[0].0.as_str(), shown(&mut u)[0].2.clone()), ("b.fbx", Some("Waiting".into())));
    let h = u.main.read_with(u.cx, |m, _| m.models[0]);
    h.update(u.cx, |w, _, _| w.failed("壊れています")).unwrap();
    assert_eq!(shown(&mut u)[0].2, Some("壊れています".into()));
}

#[gpui::test]
fn looks_of_the_model_window(cx: &mut TestAppContext) {
    use loom_viewer::{Look, View};
    let mut u = ui(cx, &["a.fbx"]);
    u.select(&["a.fbx"]);
    u.keys("enter");
    let stage = |u: &mut Ui| {
        let h = u.main.read_with(u.cx, |m, _| m.models[0]);
        h.read_with(u.cx, |w, _| w.stage.clone()).unwrap()
    };
    press_there(&mut u, "2 6 g h");
    let s = stage(&mut u);
    assert_eq!((s.look, s.wire, s.view, s.grid, s.numbers, s.person), (Look::Lit, true, View::Front, false, true, false));
    // These fly, and mean nothing here.
    press_there(&mut u, "w a s d q e ctrl-1");
    assert_eq!(stage(&mut u), s);
    press_there(&mut u, "3 7 g n");
    let s = stage(&mut u);
    assert_eq!((s.look, s.wire, s.view, s.grid, s.numbers), (Look::Uv, true, View::Side, true, false));
    assert_eq!((s.ground, s.font), (crate::theme::th().quick, crate::theme::th().font.family.to_string()));
}

fn in_model<R>(u: &mut Ui, f: impl FnOnce(&mut model::ModelWindow, &mut Window, &mut Context<model::ModelWindow>) -> R) -> R {
    let h = u.main.read_with(u.cx, |m, _| m.models[0]);
    let r = h.update(u.cx, f).unwrap();
    u.settle();
    r
}

/// Until a question that is asked in the background has its answer.
fn wait_model(u: &mut Ui, what: &str, f: impl Fn(&model::ModelWindow, &App) -> bool) {
    for _ in 0..500 {
        let h = u.main.read_with(u.cx, |m, _| m.models[0]);
        if h.read_with(u.cx, &f).unwrap() {
            return;
        }
        std::thread::sleep(Duration::from_millis(10));
        u.settle();
    }
    panic!("never: {what}");
}

/// Presses something in the window of a model by what is written on it, or drags from there.
fn click_model(u: &mut Ui, id: &'static str) {
    in_model(u, |w, _, _| w.awake());
    let h = u.main.read_with(u.cx, |m, _| m.models[0]);
    let mut c = VisualTestContext::from_window(h.into(), u.cx);
    let b = c.debug_bounds(id).unwrap_or_else(|| panic!("no {id}"));
    c.simulate_click(b.center(), Modifiers::default());
    u.settle();
}

fn hdr(w: u32, h: u32) -> String {
    format!("#?RADIANCE\nFORMAT=32-bit_rle_rgbe\n\n-Y {h} +X {w}\n")
}

#[gpui::test]
fn pictures_of_materials(cx: &mut TestAppContext) {
    use loom_viewer::{Event as E, Info, Paint, Texture};
    let mut u = ui(cx, &["Mesh/a.fbx", "Mesh/b.fbx", "Tex/A.png", "Tex/deep/a.png", "Tex/c.png"]);
    u.go("Mesh");
    u.until("listed", |m| m.items().len() == 2 && m.entries.contains_key("Tex/c.png"));
    u.select(&["Mesh/a.fbx"]);
    u.keys("enter");
    let info = || Info { textures: ["..\\..\\a.png", "..\\Tex\\c.png", "none.png"].map(|r| Texture { rel: r.into(), abs: String::new() }).to_vec(), ..Default::default() };
    in_model(&mut u, |w, _, cx| w.hears(|seq| E::Loaded { seq, info: info() }, cx));
    // Not asked for: nothing is looked for.
    assert!(in_model(&mut u, |w, _, _| w.stage.paint == Paint::Clay && w.lacks().is_empty() && w.files().is_empty()));
    click_model(&mut u, "materials");
    wait_model(&mut u, "found", |w, _| !w.files().is_empty());
    let root = u.root.clone();
    let files = in_model(&mut u, |w, _, _| w.files());
    assert_eq!(files, [Some(root.join("Tex\\A.png")), Some(root.join("Tex\\c.png")), None]);
    assert_eq!(in_model(&mut u, |w, _, _| w.lacks()), [(words::MISSING, vec!["none.png".to_string()])]);
    in_model(&mut u, |w, _, cx| w.hears(|seq| E::Texture { seq, n: 1, error: Some("使用中".into()) }, cx));
    in_model(&mut u, |w, _, cx| w.hears(|seq| E::Texture { seq: seq + 7, n: 0, error: Some("other".into()) }, cx));
    assert_eq!(in_model(&mut u, |w, _, _| w.lacks())[1], (words::UNREADABLE, vec!["c.png（使用中）".to_string()]));
    // The missing one is put there: it is found without being asked.
    fs::write(u.root.join("Tex/none.png"), "x").unwrap();
    u.until("seen", |m| m.entries.contains_key("Tex/none.png"));
    wait_model(&mut u, "found later", |w, _| w.files().iter().all(|f| f.is_some()) && w.lacks().is_empty());
    // One at a time, or none; remembered for the next window.
    click_model(&mut u, "slots");
    assert!(in_model(&mut u, |w, _, _| w.stage.paint == Paint::Slots && w.files().is_empty()));
    assert_eq!(u.main.read_with(u.cx, |m, _| m.layout.paint.clone()).as_deref(), Some("slots"));
    press_there(&mut u, "escape");
    u.select(&["Mesh/b.fbx"]);
    u.keys("enter");
    assert!(in_model(&mut u, |w, _, _| w.stage.paint == Paint::Slots));
    // Exactly one is chosen: pressing it again changes nothing.
    click_model(&mut u, "slots");
    assert!(in_model(&mut u, |w, _, _| w.stage.paint == Paint::Slots));
    click_model(&mut u, "lit");
    assert!(in_model(&mut u, |w, _, _| w.stage.paint == Paint::Clay) && u.main.read_with(u.cx, |m, _| m.layout.paint.is_none()));
}

#[gpui::test]
fn materials_of_a_model(cx: &mut TestAppContext) {
    use loom_catalog::Holds;
    use loom_viewer::{Event as E, Info, Slot, Texture};
    let mut u = ui(cx, &["a.fbx", "b.fbx", "T/w_BaseColor.png", "T/w_Normal.png", "T/w_Normal_GL.png", "T/w_ORM.png", "T/w_AO.png", "T/w_Gloss.png", "T/x_BaseColor.png", "T/other.png"]);
    u.until("listed", |m| m.entries.contains_key("T/other.png"));
    u.select(&["a.fbx"]);
    u.keys("enter");
    let slot = |name: &str, n| Slot { name: name.into(), base: n, ..Default::default() };
    let info = || Info { textures: ["T\\w_basecolor.png", "T\\x_BaseColor.png"].map(|r| Texture { rel: r.into(), abs: String::new() }).to_vec(), slots: vec![slot("Plain", Some(1)), slot("Wall", Some(0)), slot("", None)], ..Default::default() };
    in_model(&mut u, |w, _, cx| w.hears(|seq| E::Loaded { seq, info: info() }, cx));
    wait_model(&mut u, "found", |w, _| w.sought.kits.len() == 3);
    assert_eq!(in_model(&mut u, |w, _, _| w.unsaid()), [1]);
    click_model(&mut u, "tab-mats");
    assert!(has_model(&mut u, "said-0-0") && !has_model(&mut u, "strays"));
    click_model(&mut u, "material");
    click_model(&mut u, "material-1");
    assert!(has_model(&mut u, "strays") && !has_model(&mut u, "material-1") && !has_model(&mut u, "keep-5"));
    click_model(&mut u, "materials");
    wait_model(&mut u, "read", |w, _| w.files().len() == 2 && w.sought.all().count() == 5);
    let names = |u: &mut Ui| in_model(u, |w, _, _| w.sought.all().skip(2).map(|s| s.name.clone()).collect::<Vec<_>>());
    // Of the same normals once, and the occlusion that is there alone.
    assert_eq!(names(&mut u), ["w_ORM.png", "w_AO.png", "w_Normal.png"]);
    // The unknown one is the last of the set. Pressing its button twice opens and closes the list.
    let n = in_model(&mut u, |w, _, _| w.sought.kits[1].as_ref().unwrap().sheets.iter().position(|s| s.name == "w_Gloss.png").unwrap());
    assert_eq!(n, 5);
    click_model(&mut u, "said-5-0");
    assert!(has_model(&mut u, "say-4"));
    click_model(&mut u, "said-5-0");
    assert!(!has_model(&mut u, "say-4"));
    click_model(&mut u, "said-5-0");
    click_model(&mut u, "say-4");
    assert!(!has_model(&mut u, "strays") && !has_model(&mut u, "say-4") && in_model(&mut u, |w, _, _| w.unsaid().is_empty()));
    assert_eq!(names(&mut u), ["w_Gloss.png", "w_ORM.png", "w_AO.png", "w_Normal.png"]);
    // Only for this model.
    in_model(&mut u, |w, window, cx| w.step(1, window, cx));
    in_model(&mut u, |w, _, cx| w.hears(|seq| E::Loaded { seq, info: info() }, cx));
    wait_model(&mut u, "the other", |w, _| w.sought.kits.len() == 3);
    assert_eq!(in_model(&mut u, |w, _, _| w.unsaid()), [1]);
    in_model(&mut u, |w, window, cx| w.step(-1, window, cx));
    in_model(&mut u, |w, _, cx| w.hears(|seq| E::Loaded { seq, info: info() }, cx));
    wait_model(&mut u, "the first again", |w, _| w.sought.kits.len() == 3);
    in_model(&mut u, |w, _, _| assert!(w.unsaid().is_empty()));
    click_model(&mut u, "material");
    click_model(&mut u, "material-1");
    // An end that is not that of the file is not taken.
    let input = in_model(&mut u, |w, _, _| w.mats.edits.values().next().unwrap().input.clone());
    assert_eq!(input.read_with(u.cx, |i, _| i.text().to_string()), "_Gloss");
    input.update(u.cx, |i, cx| i.set_text("_Shine", cx));
    u.settle();
    click_model(&mut u, "keep-5");
    assert!(has_model(&mut u, "keep-5") && u.main.read_with(u.cx, |m, _| m.ends.row_of("w_Gloss.png").is_none()));
    input.update(u.cx, |i, cx| i.set_text("_Gloss", cx));
    u.settle();
    click_model(&mut u, "keep-5");
    assert_eq!(u.main.read_with(u.cx, |m, _| m.ends.row_of("w_Gloss.png").map(|r| r.channels[0])), Some(Holds::Roughness));
    wait_model(&mut u, "known", |w, _| w.sought.kits[1].as_ref().unwrap().sheets.iter().all(|s| s.row.is_some()));
    assert!(!has_model(&mut u, "keep-5") && in_model(&mut u, |w, _, _| w.mats.edits.is_empty()));
    // Back to what it was: nothing is left to be saved.
    let gl = in_model(&mut u, |w, _, _| w.sought.kits[1].as_ref().unwrap().sheets.iter().position(|s| s.name == "w_Normal.png").unwrap());
    assert_eq!(gl, 1);
    click_model(&mut u, "green-1-OpenGL");
    assert!(has_model(&mut u, "keep-1"));
    click_model(&mut u, "green-1-DirectX");
    assert!(!has_model(&mut u, "keep-1"));
    click_model(&mut u, "green-1-OpenGL");
    click_model(&mut u, "unsay-1");
    assert!(!has_model(&mut u, "keep-1"));
    // Keys that are typed into the box do nothing to the model.
    click_model(&mut u, "green-1-OpenGL");
    let wire = in_model(&mut u, |w, window, cx| {
        let f = w.mats.edits.values().next().unwrap().input.read(cx).focus.clone();
        window.focus(&f, cx);
        w.stage.wire
    });
    press_there(&mut u, "2");
    assert_eq!(in_model(&mut u, |w, _, _| w.stage.wire), wire);
    press_there(&mut u, "escape");
    press_there(&mut u, "2");
    assert_eq!(in_model(&mut u, |w, _, _| w.stage.wire), !wire);
}

/// Whether something is there in the window of a model.
fn has_model(u: &mut Ui, id: &'static str) -> bool {
    let h = u.main.read_with(u.cx, |m, _| m.models[0]);
    VisualTestContext::from_window(h.into(), u.cx).debug_bounds(id).is_some()
}

#[gpui::test]
fn panel_of_the_model_window(cx: &mut TestAppContext) {
    use loom_viewer::{Count, Event as E, Info, Look, Paint, Solid, Take};
    use panel::Tab;
    let mut u = ui(cx, &["a.fbx", "b.fbx", "c.fbx"]);
    u.select(&["a.fbx"]);
    u.keys("enter");
    let come = |u: &mut Ui, i: Info| in_model(u, |w, _, cx| w.hears(|seq| E::Loaded { seq, info: i }, cx));
    let count = |level, triangles, blunt| Count { level, triangles, blunt, ..Default::default() };
    let solids = ["UCX_a", "UCX_b", "UBX_c"].map(|n| Solid { name: n.into(), lonely: n == "UCX_b" }).to_vec();
    let full = || Info { triangles: 100, meters: true, colors: true, solids: solids.clone(), lods: vec![count(0, 100, 0), count(1, 40, 2)], ..Default::default() };
    // Open from the start, with nothing to warn of.
    come(&mut u, Info { triangles: 7, ..Default::default() });
    assert!(has_model(&mut u, "tab-details") && !has_model(&mut u, "trouble-0"));
    assert_eq!(in_model(&mut u, |w, _, _| (w.tab, w.count().unwrap().triangles)), (Tab::Details, 7));
    // What is not there cannot be pressed.
    click_model(&mut u, "tab-view");
    for id in ["colors", "solids", "bones"] {
        click_model(&mut u, id);
    }
    assert!(in_model(&mut u, |w, _, _| w.stage.paint == Paint::Clay && !w.stage.solids && !w.stage.bones) && !has_model(&mut u, "lod-0"));

    // Levels: one at a time, with its own numbers, and back to the first with the next model.
    press_there(&mut u, "right");
    come(&mut u, full());
    click_model(&mut u, "lod-1");
    assert_eq!(in_model(&mut u, |w, _, _| (w.stage.lod, w.count().unwrap().triangles)), (1, 40));
    for id in ["normals", "backs", "pivots", "solids"] {
        click_model(&mut u, id);
    }
    assert!(in_model(&mut u, |w, _, _| w.stage.normals && w.stage.backs && w.stage.pivots && w.stage.solids));
    // Saved again, it stays at its level; without that level it cannot.
    in_model(&mut u, |w, window, cx| w.show(w.item.clone(), true, window, cx));
    come(&mut u, full());
    assert_eq!(in_model(&mut u, |w, _, _| w.stage.lod), 1);
    in_model(&mut u, |w, window, cx| w.show(w.item.clone(), true, window, cx));
    come(&mut u, Info { lods: vec![count(0, 100, 0)], ..full() });
    assert_eq!(in_model(&mut u, |w, _, _| w.stage.lod), 0);

    // A collision without a mesh, and one more that the viewer finds later. The line about them leads to where they are.
    in_model(&mut u, |w, _, cx| w.hears(|seq| E::Flaws { seq: seq + 1, flaws: vec![(true, true); 3] }, cx));
    in_model(&mut u, |w, _, cx| w.hears(|seq| E::Flaws { seq, flaws: vec![(false, true), (false, false), (false, false)] }, cx));
    assert!(in_model(&mut u, |w, _, _| matches!(w.troubles()[..], [panel::Trouble::Solids(2)])));
    click_model(&mut u, "solids");
    click_model(&mut u, "tab-details");
    click_model(&mut u, "trouble-0");
    assert_eq!(in_model(&mut u, |w, _, _| (w.tab, w.stage.solids)), (Tab::View, true));

    // Colours of vertices: plain where there are none, and there again with the next that has some.
    // A channel is offered whatever is seen, and brings the colours with it.
    click_model(&mut u, "uv");
    click_model(&mut u, "channel-2");
    assert_eq!(in_model(&mut u, |w, _, _| (w.stage.look, w.stage.paint, w.stage.channel)), (Look::Lit, Paint::Colors, 2));
    assert_eq!(u.main.read_with(u.cx, |m, _| m.layout.paint.clone()).as_deref(), Some("colors"));
    click_model(&mut u, "slots");
    click_model(&mut u, "colors");
    assert_eq!(in_model(&mut u, |w, _, _| w.stage.channel), 2);
    press_there(&mut u, "right");
    come(&mut u, Info::default());
    assert!(!has_model(&mut u, "channel-2") && in_model(&mut u, |w, _, _| w.flaws.is_empty() && w.troubles().is_empty()));
    press_there(&mut u, "left");
    come(&mut u, full());
    assert!(has_model(&mut u, "channel-2"));
    // One look at a time; lines go on top of each.
    click_model(&mut u, "uv");
    click_model(&mut u, "wire");
    assert_eq!(in_model(&mut u, |w, _, _| (w.stage.look, w.stage.wire)), (Look::Uv, true));
    click_model(&mut u, "colors");
    assert_eq!(in_model(&mut u, |w, _, _| (w.stage.look, w.stage.paint)), (Look::Lit, Paint::Colors));
    assert_eq!(u.main.read_with(u.cx, |m, _| m.layout.paint.clone()).as_deref(), Some("colors"));
    click_model(&mut u, "lit");
    assert_eq!(in_model(&mut u, |w, _, _| (w.stage.look, w.stage.paint)), (Look::Lit, Paint::Clay));

    // The list of animations takes the place of the tabs, and gives it back; also to a closed panel.
    let take = |n: &str| Take { name: n.into(), start: 0, end: 9, moves: (0, 9) };
    come(&mut u, Info { takes: vec![take("a"), take("b")], fps: 30.0, ..full() });
    click_model(&mut u, "take");
    assert!(has_model(&mut u, "take-1") && !has_model(&mut u, "tab-view"));
    click_model(&mut u, "takes-close");
    assert!(!has_model(&mut u, "take-1") && has_model(&mut u, "tab-view"));
    click_model(&mut u, "panel");
    assert!(!has_model(&mut u, "tab-view"));
    click_model(&mut u, "take");
    click_model(&mut u, "takes-close");
    assert!(!has_model(&mut u, "take-1") && !has_model(&mut u, "tab-view"));
    // The next window looks like this one.
    press_there(&mut u, "escape");
    u.select(&["a.fbx"]);
    u.keys("enter");
    assert_eq!(in_model(&mut u, |w, _, _| (w.panel, w.tab, w.stage.wire, w.stage.solids)), (false, Tab::View, false, false));
    // The help goes over it, and the button for the panel closes both.
    press_there(&mut u, "f1");
    click_model(&mut u, "panel");
    assert!(!in_model(&mut u, |w, _, _| w.beside()));
    click_model(&mut u, "panel");
    assert!(has_model(&mut u, "tab-view"));
}

/// What is above and below the picture has room in every width that a window can have, and nothing changes its place.
#[gpui::test]
fn rows_of_the_model_window(cx: &mut TestAppContext) {
    use loom_viewer::{Event as E, Info, Take};
    let mut u = ui(cx, &["a.fbx", "b.fbx"]);
    u.select(&["a.fbx"]);
    u.keys("enter");
    let come = |u: &mut Ui, i: Info| in_model(u, |w, _, cx| w.hears(|seq| E::Loaded { seq, info: i }, cx));
    let at = |u: &mut Ui, id: &'static str| {
        let h = u.main.read_with(u.cx, |m, _| m.models[0]);
        VisualTestContext::from_window(h.into(), u.cx).debug_bounds(id)
    };
    let looks = ["lit", "materials", "slots", "colors", "uv"];
    let rest = ["wire", "bones", "before", "after", "help", "panel"];
    let takes = ["a_long_name_of_an_animation", "b"].map(|n| Take { name: n.into(), start: 10000, end: 99999, moves: (10000, 99999) }).to_vec();
    let full = || Info { triangles: 9, colors: true, bones: 3, fps: 29.97, takes: takes.clone(), ..Default::default() };
    // The smallest window is 720 wide, which is 480 at a scale of 150 %.
    for wide in [480.0, 600.0, 639.0, 640.0, 699.0, 700.0, 799.0, 800.0, 1200.0] {
        let h = u.main.read_with(u.cx, |m, _| m.models[0]);
        VisualTestContext::from_window(h.into(), u.cx).simulate_resize(size(px(wide), px(420.0)));
        u.settle();
        come(&mut u, full());
        let place = |u: &mut Ui| looks.iter().chain(&rest).map(|id| at(u, id).unwrap()).collect::<Vec<_>>();
        let all = place(&mut u);
        assert!(all.windows(2).all(|w| w[0].right() <= w[1].left() + px(0.5) || w[0].bottom() <= w[1].top()), "{wide}: {all:?}");
        assert!(all.iter().all(|b| b.left() >= px(0.0) && b.right() <= px(wide)), "{wide}: {all:?}");
        let rows = |v: &[Bounds<Pixels>]| v.iter().all(|b| (b.center().y - v[0].center().y).abs() < px(2.0));
        assert!(rows(&all[..5]) && rows(&all[5..]) && rows(&all) == (wide >= 700.0), "{wide}: {all:?}");
        assert_eq!(at(&mut u, "place").is_some(), wide >= 800.0);
        let last = at(&mut u, "take").unwrap();
        assert!(last.right() <= px(wide - 7.0) && last.size.width >= px(39.0), "{wide}: {last:?}");
        // Neither what is chosen nor another model moves any of it.
        for id in looks {
            click_model(&mut u, id);
            assert_eq!(place(&mut u), all, "{wide}: {id}");
        }
        come(&mut u, Info { triangles: 9, ..Default::default() });
        assert_eq!(place(&mut u), all, "{wide}: a model without anything");
        click_model(&mut u, "lit");
    }
}

#[gpui::test]
fn light_of_the_model_window(cx: &mut TestAppContext) {
    use loom_viewer::Event as E;
    let mut u = ui(cx, &["a.fbx", "T/sky.hdr", "T/square.hdr"]);
    fs::write(u.root.join("T/sky.hdr"), hdr(64, 32)).unwrap();
    fs::write(u.root.join("T/square.hdr"), hdr(64, 64)).unwrap();
    let shared = u.root.join(loom_catalog::SHARED);
    fs::write(&shared, r#"{"name":"P","other":5}"#).unwrap();
    u.select(&["a.fbx"]);
    u.keys("enter");
    assert_eq!(in_model(&mut u, |w, _, _| w.stage.light.clone()), Default::default());
    click_model(&mut u, "tab-light");
    let light = in_model(&mut u, |w, _, _| w.light.clone());
    // Only what can be a light is offered.
    click_model(&mut u, "light-pick");
    let l = light.clone();
    wait_model(&mut u, "choices", move |_, cx| l.read(cx).offered() == ["T/sky.hdr"]);
    light.update(u.cx, |p, cx| p.choose(Some("T/sky.hdr".into()), cx));
    let sky = u.root.join("T\\sky.hdr");
    let file = sky.clone();
    wait_model(&mut u, "used", move |w, _| w.stage.light.image.as_ref() == Some(&file));
    // One that is not fit changes nothing, and says why.
    let square = u.root.join("T\\square.hdr");
    light.update(u.cx, |p, cx| p.take(square, cx));
    let l = light.clone();
    wait_model(&mut u, "refused", move |_, cx| l.read(cx).says().is_some_and(|e| e.contains("64 × 64")));
    assert_eq!(in_model(&mut u, |w, _, _| w.stage.light.image.clone()), Some(sky.clone()));
    // Turned with the mouse, in the picture of the viewer.
    in_model(&mut u, |w, _, cx| w.hears(|_| E::Turned(33.04), cx));
    click_model(&mut u, "light-back");
    let now = in_model(&mut u, |w, _, _| w.stage.light.clone());
    assert_eq!((now.turn, now.back, now.ev), (33.04, true, 0.0));
    assert!(!fs::read_to_string(&shared).unwrap().contains("viewer_light"));
    // Saved only now, beside what is there; and the settings know it.
    click_model(&mut u, "light-save");
    let text = fs::read_to_string(&shared).unwrap();
    assert!(text.contains("\"T/sky.hdr\"") && text.contains("33.0") && text.contains("\"other\": 5") && text.contains("\"P\""), "{text}");
    let mark = fs::metadata(&shared).unwrap().modified().unwrap();
    click_model(&mut u, "light-save"); // nothing to save
    assert_eq!(fs::metadata(&shared).unwrap().modified().unwrap(), mark);
    // Back to what is saved.
    light.update(u.cx, |p, cx| {
        p.value.brightness = 2.0;
        p.choose(None, cx);
    });
    u.settle();
    assert_eq!(in_model(&mut u, |w, _, _| w.stage.light.clone()), loom_viewer::Light { turn: 33.04, ev: 2.0, back: true, image: None });
    click_model(&mut u, "light-revert");
    let file = sky.clone();
    wait_model(&mut u, "back again", move |w, _| w.stage.light.image.as_ref() == Some(&file) && w.stage.light.ev == 0.0 && w.stage.light.turn == 33.0);
    // The viewer finds that it is broken.
    let file = sky.clone();
    in_model(&mut u, |w, _, cx| w.hears(|_| E::NoPanorama { image: file, error: "eof".into() }, cx));
    assert!(in_model(&mut u, |w, _, _| w.stage.light.image.is_none()) && light.read_with(u.cx, |p, _| p.says()).unwrap().contains("壊れて"));
    // The next window starts with it. Saved in the settings, it changes what nobody has touched.
    press_there(&mut u, "escape");
    u.select(&["a.fbx"]);
    u.keys("enter");
    let file = sky.clone();
    wait_model(&mut u, "from the start", move |w, _| w.stage.light.image.as_ref() == Some(&file) && w.stage.light.back);
    u.main.update_in(u.cx, |m, w, cx| m.open_setup(Some(setup::Page::Project), w, cx));
    u.settle();
    let set = u.main.read_with(u.cx, |m, _| m.set_light.get().unwrap().clone());
    set.update(u.cx, |p, cx| {
        p.value.brightness = -1.0;
        p.choose(None, cx);
        p.save(cx);
    });
    u.settle();
    let now = in_model(&mut u, |w, _, _| w.stage.light.clone());
    assert_eq!((now.image, now.ev), (None, -1.0));
    // A file that may not be written.
    let mut p = fs::metadata(&shared).unwrap().permissions();
    p.set_readonly(true);
    fs::set_permissions(&shared, p.clone()).unwrap();
    set.update(u.cx, |p, cx| {
        p.value.turn = 10.0;
        p.save(cx);
    });
    u.settle();
    assert!(set.read_with(u.cx, |p, _| p.says()).unwrap().contains("読み取り専用"));
    #[allow(clippy::permissions_set_readonly_false)]
    p.set_readonly(false);
    fs::set_permissions(&shared, p).unwrap();
}

#[gpui::test]
fn sliders_of_the_light(cx: &mut TestAppContext) {
    let mut u = ui(cx, &["a.fbx"]);
    u.select(&["a.fbx"]);
    u.keys("enter");
    click_model(&mut u, "tab-light");
    let h = u.main.read_with(u.cx, |m, _| m.models[0]);
    let light = in_model(&mut u, |w, _, _| w.light.clone());
    let mut c = VisualTestContext::from_window(h.into(), u.cx);
    let (turn, bright) = (c.debug_bounds("turn").unwrap(), c.debug_bounds("bright").unwrap());
    c.simulate_mouse_down(turn.center(), MouseButton::Left, Modifiers::default());
    c.run_until_parked();
    assert!((light.read_with(&c, |p, _| p.value.turn) - 180.0).abs() < 2.0);
    // Far outside of the slider it goes on, and stops at the end.
    c.simulate_mouse_move(turn.center() + point(px(900.0), px(-300.0)), MouseButton::Left, Modifiers::default());
    assert_eq!(light.read_with(&c, |p, _| p.value.turn), 360.0);
    c.simulate_mouse_up(turn.center(), MouseButton::Left, Modifiers::default());
    c.run_until_parked();
    c.simulate_mouse_move(turn.center(), None, Modifiers::default());
    assert_eq!(light.read_with(&c, |p, _| p.value.turn), 360.0);
    c.simulate_mouse_down(bright.origin + point(px(1.0), px(5.0)), MouseButton::Left, Modifiers::default());
    c.simulate_mouse_up(bright.origin, MouseButton::Left, Modifiers::default());
    c.run_until_parked();
    assert_eq!(light.read_with(&c, |p, _| p.value.brightness), -4.0);
    assert_eq!(h.read_with(&c, |w, _| w.stage.light.ev).unwrap(), -4.0);
}

#[gpui::test]
fn the_name_gives_way_to_the_details(cx: &mut TestAppContext) {
    let mut u = ui(cx, &["a.png"]);
    let wide = |u: &mut Ui, id: &str| u.main.read_with(u.cx, |m, _| f32::from(m.head_places(0).into_iter().find(|h| h.0 == id).unwrap().1.size.width));
    let details = |u: &mut Ui, open: bool| {
        u.main.update(u.cx, |m, cx| {
            m.layout.details_open = open;
            cx.notify();
        });
        u.settle();
    };
    let drag = |u: &mut Ui, id: &str, by: f32| {
        let b = u.main.read_with(u.cx, |m, _| m.head_places(0).into_iter().find(|h| h.0 == id).unwrap().1);
        let from = point(b.right() + px(8.0), b.center().y);
        u.cx.simulate_mouse_down(from, MouseButton::Left, Modifiers::default());
        for x in [2.0, by] {
            u.cx.simulate_mouse_move(from + point(px(x), px(0.0)), MouseButton::Left, Modifiers::default());
            u.settle();
        }
        u.drop(from + point(px(by), px(0.0)));
    };
    details(&mut u, false);
    // The name gets a width of its own that just fits.
    drag(&mut u, "name", -10.0);
    let (name, time) = (wide(&mut u, "name"), wide(&mut u, "time"));
    details(&mut u, true);
    let less = wide(&mut u, "name");
    assert!(less < name - 50.0, "{less} {name}");
    assert_eq!(wide(&mut u, "time"), time);
    let ends = |u: &mut Ui| u.main.read_with(u.cx, |m, _| (m.head_places(0).last().unwrap().1.right(), m.pane_at[0].get().right()));
    let (end, pane) = ends(&mut u);
    assert!(end <= pane, "{end:?} {pane:?}");
    // It comes back with the room.
    details(&mut u, false);
    assert_eq!(wide(&mut u, "name"), name);
    // Another border is moved while it gives way: the name stays where it is seen.
    details(&mut u, true);
    drag(&mut u, "time", 60.0);
    assert_eq!((wide(&mut u, "name"), wide(&mut u, "time")), (less.round(), time + 60.0));
    // What was made wider than the pane stays so.
    let (end, pane) = ends(&mut u);
    assert!(end > pane, "{end:?} {pane:?}");
}

#[gpui::test]
fn no_gap_behind_the_tabs(cx: &mut TestAppContext) {
    let long = "A folder with quite a long name that no tab has room for";
    let mut u = ui(cx, &[&format!("{long}/a.png"), "B/b.png"]);
    u.go(long);
    u.main.update(u.cx, |m, cx| m.split(false, cx));
    u.settle();
    u.main.update(u.cx, |m, cx| m.open_tab(long.into(), cx));
    u.settle();
    u.main.read_with(u.cx, |m, _| {
        let (row, last) = (m.tab_scroll.bounds(), m.tab_bounds(1).unwrap());
        assert!((row.right() - last.right()).abs() < px(1.0), "{row:?} {last:?}");
        assert_eq!(last.size.width, px(200.0));
    });
}

#[gpui::test]
fn long_names_of_tiles_go_on_below(cx: &mut TestAppContext) {
    let mut u = ui(cx, &["a.png", "T_Bld_PlasterWall_Damaged_01_BaseColor.png", "D/b.png"]);
    let lines = |u: &mut Ui| u.main.update_in(u.cx, |m, w, _| m.name_lines(0, 130.0, w));
    assert!(lines(&mut u) > 1);
    u.keys("ctrl-1");
    u.settle();
    u.go("D");
    assert_eq!(lines(&mut u), 1);
}

#[gpui::test]
fn animations_of_the_model_window(cx: &mut TestAppContext) {
    use loom_viewer::{Event as E, Info, Take};
    let mut u = ui(cx, &["a.fbx", "b.fbx"]);
    u.select(&["a.fbx"]);
    u.keys("enter");
    let take = |name: &str, start, end, moves| Take { name: name.into(), start, end, moves };
    let info = |takes: Vec<Take>, bones| Info { triangles: 12, takes, bones, fps: 30.0, ..Default::default() };
    let now = |u: &mut Ui| in_model(u, |w, _, _| (w.playing.on, w.playing.take, w.playing.frame));
    let has = |u: &mut Ui, id| {
        let h = u.main.read_with(u.cx, |m, _| m.models[0]);
        VisualTestContext::from_window(h.into(), u.cx).debug_bounds(id).is_some()
    };
    // Nothing moves: no bar, and no keys for it.
    let come = |u: &mut Ui, i: Info| in_model(u, |w, _, cx| w.hears(|seq| E::Loaded { seq, info: i }, cx));
    come(&mut u, info(vec![], 0));
    press_there(&mut u, "space .");
    assert_eq!((now(&mut u), has(&mut u, "play")), ((false, 0, 0), false));
    click_model(&mut u, "bones");
    assert!(!in_model(&mut u, |w, _, _| w.stage.bones));

    press_there(&mut u, "right");
    come(&mut u, info(vec![take("Idle", 101, 141, (101, 120))], 7));
    assert_eq!((now(&mut u), has(&mut u, "play"), has(&mut u, "take")), ((false, 0, 101), true, false));
    press_there(&mut u, "space");
    assert_eq!(now(&mut u), (true, 0, 101));
    in_model(&mut u, |w, _, cx| w.hears(|seq| E::Frame { seq, turn: 1, take: 0, frame: 110, on: true }, cx));
    // One frame on: it stops there. What the viewer said before it heard of that does not count.
    press_there(&mut u, ".");
    in_model(&mut u, |w, _, cx| w.hears(|seq| E::Frame { seq, turn: 1, take: 0, frame: 112, on: true }, cx));
    assert_eq!(now(&mut u), (false, 0, 111));
    press_there(&mut u, ", ,");
    assert_eq!(now(&mut u), (false, 0, 109));
    // The middle of the track; then the arrows still go to the next model.
    click_model(&mut u, "frames");
    assert_eq!(now(&mut u), (false, 0, 121));
    // A button that was pressed before does not take the key away.
    click_model(&mut u, "loop");
    click_model(&mut u, "speed-0");
    click_model(&mut u, "bones");
    press_there(&mut u, "space");
    assert_eq!(now(&mut u), (true, 0, 121));
    assert_eq!(in_model(&mut u, |w, _, _| (w.stage.loops, w.stage.speed, w.stage.bones)), (false, 0.25, true));
    assert_eq!(u.main.read_with(u.cx, |m, _| (m.layout.loops, m.layout.speed, m.layout.bones)), (false, 0.25, true));

    // Saved again: the viewer tells what it kept.
    in_model(&mut u, |w, window, cx| w.show(w.item.clone(), true, window, cx));
    come(&mut u, info(vec![take("Idle", 101, 141, (101, 120)), take("Run", 0, 20, (0, 20))], 7));
    assert_eq!(now(&mut u), (true, 0, 121));
    // Another one from the list begins at its beginning and goes on playing.
    click_model(&mut u, "take");
    click_model(&mut u, "take-1");
    assert_eq!(now(&mut u), (true, 1, 0));
    click_model(&mut u, "play");
    assert_eq!(now(&mut u), (false, 1, 0));

    press_there(&mut u, "left");
    assert_eq!(in_model(&mut u, |w, _, _| w.item.rel.clone()), "a.fbx");
    // Nothing but bones: they are seen, whatever was chosen, and that stays as it was.
    in_model(&mut u, |w, _, cx| w.keep(|s| s.bones = false, cx));
    come(&mut u, Info { triangles: 0, ..info(vec![take("Idle", 0, 80, (0, 80))], 112) });
    assert_eq!(now(&mut u), (false, 0, 0));
    click_model(&mut u, "bones");
    assert!(!in_model(&mut u, |w, _, _| w.stage.bones));
}

/// A project of Unreal below the root, as the scripts leave it.
fn unreal(root: &Path) {
    let a = root.join("Tex/a.png").to_string_lossy().replace('\\', "/");
    let of = |path: &str, name: &str, options: serde_json::Value| serde_json::json!({"path": format!("{path}/{name}"), "name": name, "parent": "/Game/M/MM", "base_color_by": "auto", "textures": {}, "base_color_options": options});
    let color = |name: &str, first: bool| serde_json::json!({"parameter": name, "color": [0.0, 1.0, 0.0, 1.0], "mask": false, "initial": first, "selected": first});
    let list = serde_json::json!({"catalog_version": 1, "materials": [
        of("/Game/M/Prop", "MI_Wood", serde_json::json!([{"parameter": "Base", "texture": "/Game/T/A.A", "mask": false, "initial": true, "selected": true, "source": a}, color("Tint", false)])),
        of("/Game/M/Prop", "MI_Leaf", serde_json::json!([color("Leaf", true), color("Tip", false)])),
        of("/Game/M/Bld", "MI_Wall", serde_json::json!([{"parameter": "Base", "texture": "/Game/T/W.W", "mask": false, "initial": true, "selected": true}])),
        of("/Game/M/Bld", "MI_None", serde_json::json!([]))]});
    put(&root.join("UE/Saved/Loom/all_materials.json"), &list.to_string());
    put(&root.join("UE/Saved/Loom/all_materials_raw.json"), r#"{"raw_version":1,"textures":{"/Game/T/A.A":{},"/Game/T/Dummy/W.W":{}}}"#);
}

fn click(u: &mut Ui, what: &'static str) {
    let at = u.cx.debug_bounds(what).unwrap_or_else(|| panic!("{what} is not drawn")).center();
    u.cx.simulate_click(at, Modifiers::default());
    u.settle();
}

#[gpui::test]
fn materials_of_unreal(cx: &mut TestAppContext) {
    let mut u = ui(cx, &["Tex/a.png", "UE/P.uproject"]);
    unreal(&u.root.clone());
    let rules = u.root.join("UE").join(crate::ue::SETTINGS);
    put(&rules, r#"{"version":1,"parents":{"/Game/M/MM":{"texture":["Keep"]}}}"#);
    // The only one in the project is found by itself, and nothing is written for that.
    click(&mut u, "open-ue");
    u.until("read", |m| m.ue_front() && m.ue.shown.len() == 4);
    assert!(!u.root.join(loom_catalog::SHARED).exists());
    let names = |u: &mut Ui| u.main.read_with(u.cx, |m, _| m.ue.shown.iter().map(|i| m.ue.list.as_ref().unwrap().materials[*i].name.clone()).collect::<Vec<_>>());
    assert_eq!(names(&mut u), ["MI_Leaf", "MI_None", "MI_Wall", "MI_Wood"]);
    for (chip, want) in [("ue-only-1", "MI_Wood"), ("ue-only-2", "MI_Leaf"), ("ue-only-3", "MI_Wall"), ("ue-only-4", "MI_None"), ("ue-only-5", "MI_Leaf")] {
        click(&mut u, chip);
        assert_eq!(names(&mut u), [want]);
    }
    click(&mut u, "ue-only-0");
    // The search box is one of its own.
    u.keys("ctrl-f");
    u.cx.simulate_input("wo, wall");
    u.settle();
    assert_eq!(names(&mut u), ["MI_Wall", "MI_Wood"]);
    assert!(u.main.read_with(u.cx, |m, _| m.tabs.cur().query.text.is_empty()));
    u.keys("escape escape");
    assert_eq!(names(&mut u).len(), 4);
    // By key to the last one, and another colour for it.
    u.keys("end");
    assert_eq!(u.main.read_with(u.cx, |m, _| m.ue.at.clone()).as_deref(), Some("/Game/M/Prop/MI_Wood"));
    let text = |_: &Ui| fs::read_to_string(&rules).unwrap();
    assert!(u.cx.debug_bounds("ue-auto").is_none());
    click(&mut u, "ue-base-1");
    assert!(text(&u).contains("\"Tint\"") && text(&u).contains("Keep"));
    click(&mut u, "ue-auto");
    assert!(!text(&u).contains("Tint") && text(&u).contains("Keep"));
    // Choosing the automatic one says nothing more than that.
    click(&mut u, "ue-base-1");
    click(&mut u, "ue-base-0");
    assert!(!text(&u).contains("materials"));
    // Stand-ins go into the same file.
    u.main.update(u.cx, |m, cx| m.set_placeholder("/Game/T/Dummy", true, cx));
    assert!(text(&u).contains("/Game/T/Dummy") && text(&u).contains("Keep"));
    // Files come to the front again with a folder; the tab stays until it is closed.
    u.go("Tex");
    assert!(u.main.read_with(u.cx, |m, _| m.ue.open && !m.ue_front()));
    click(&mut u, "open-ue");
    u.keys("ctrl-w");
    assert!(u.main.read_with(u.cx, |m, _| !m.ue.open && m.tabs.list.len() == 1));
    // Another one is remembered for everybody.
    put(&u.root.join("Other/Q.uproject"), "{}");
    let q = u.root.join("Other/Q.uproject");
    click(&mut u, "open-ue");
    u.main.update(u.cx, |m, cx| m.use_uproject(&q, cx));
    u.until("empty", |m| m.ue.uproject.as_ref() == Some(&q) && m.ue.list.is_none());
    assert!(fs::read_to_string(u.root.join(loom_catalog::SHARED)).unwrap().contains("Other/Q.uproject"));
}

fn folders_of_tabs(u: &mut Ui) -> (Vec<String>, usize) {
    u.main.read_with(u.cx, |m, _| (m.tabs.list.iter().map(|t| t.panes[t.at].p.folder.clone()).collect(), m.tabs.at))
}

#[gpui::test]
fn pinned_tabs_and_workspaces(cx: &mut TestAppContext) {
    let mut u = ui(cx, &["A/a.txt", "B/b.txt", "C/c.txt"]);
    for d in ["A", "B"] {
        u.main.update(u.cx, |m, cx| m.open_tab(d.into(), cx));
        u.settle();
    }
    assert_eq!(folders_of_tabs(&mut u), (vec!["".into(), "A".into(), "B".into()], 2));
    // Pinned from the menu of the tab: it goes to the left, and does not close.
    let at = u.main.read_with(u.cx, |m, _| m.tab_place(2));
    let v = u.right_click(at);
    assert!(v.iter().any(|i| i == "tab-pin") && v.iter().any(|i| i == "tab-save"), "{v:?}");
    u.pick("tab-pin");
    assert_eq!(folders_of_tabs(&mut u), (vec!["B".into(), "".into(), "A".into()], 0));
    u.keys("ctrl-w");
    assert_eq!(folders_of_tabs(&mut u).0.len(), 3);
    // All of them under a name.
    u.menu_on(context::On::Spaces, &[]);
    u.pick("space-save");
    u.cx.simulate_input("制作");
    u.keys("enter");
    let id = u.main.read_with(u.cx, |m, _| (m.spaces.list.len() == 1 && m.spaces.list[0].name == "制作" && !m.spaces.list[0].one).then(|| m.spaces.list[0].id)).unwrap();
    // Something else, and back to it, with its pin.
    u.main.update(u.cx, |m, cx| {
        m.tabs.at = 1;
        m.close_tab(cx);
        m.go("C".into(), cx);
    });
    u.settle();
    let other = folders_of_tabs(&mut u);
    assert_eq!(other.0.len(), 2);
    u.main.update(u.cx, |m, cx| m.open_space(id, cx));
    u.settle();
    assert_eq!(folders_of_tabs(&mut u), (vec!["B".into(), "".into(), "A".into()], 0));
    assert!(u.main.read_with(u.cx, |m, _| m.tabs.list[0].pinned && !m.tabs.list[1].pinned));
    u.main.update(u.cx, |m, cx| m.tabs_back(cx));
    u.settle();
    assert_eq!(folders_of_tabs(&mut u), other);
    // A single one comes beside the one in front.
    let tab = u.main.read_with(u.cx, |m, _| m.tabs.list[1].id);
    u.main.update_in(u.cx, |m, w, cx| m.ask_name(super::spaces::Naming::Tab(tab), w, cx));
    u.keys("enter");
    let one = u.main.read_with(u.cx, |m, _| m.spaces.list.iter().find(|s| s.one).unwrap().id);
    u.main.update(u.cx, |m, cx| m.open_space(one, cx));
    u.settle();
    assert_eq!(folders_of_tabs(&mut u).0.len(), 3);
    // Deleted with a way back.
    u.main.update(u.cx, |m, cx| m.drop_space(id, cx));
    assert_eq!(u.main.read_with(u.cx, |m, _| m.spaces.list.len()), 1);
    u.main.update(u.cx, |m, cx| m.undo(false, cx));
    assert!(u.main.read_with(u.cx, |m, _| m.spaces.get(id).is_some()));
}

#[gpui::test]
fn collections_of_what_was_opened(cx: &mut TestAppContext) {
    let mut u = ui(cx, &["A/a.png", "A/b.txt", "B/c.png"]);
    let rule = |from: Option<&str>, days, kinds| loom_catalog::Rule { dir: None, deep: true, from: from.map(Into::into), days, filter: serde_json::to_value(crate::filter::Filter { kinds, ..Default::default() }).unwrap() };
    let found = |u: &mut Ui, r: &loom_catalog::Rule| u.main.read_with(u.cx, |m, _| m.rule_files(r).iter().map(|e| e.rel.clone()).collect::<Vec<_>>());
    for f in ["A/a.png", "B/c.png", "A/b.txt", "A/a.png"] {
        u.main.update(u.cx, |m, cx| {
            m.launch(f, crate::launch::How::Default, cx);
            m.keep_opened();
        });
    }
    // The last one first, each once.
    assert_eq!(found(&mut u, &rule(Some("opened"), 30, 0)), ["A/a.png", "A/b.txt", "B/c.png"]);
    assert_eq!(found(&mut u, &rule(Some("changed"), 1, 0)).len(), 3);
    assert_eq!(found(&mut u, &rule(None, 0, 0)).len(), 3);
    assert!(found(&mut u, &rule(Some("newer version"), 0, 0)).is_empty());
    u.go("B");
    u.main.update(u.cx, |m, _| m.keep_opened());
    assert!(found(&mut u, &rule(Some("opened-dirs"), 0, 1)).contains(&"B".to_string()));
    // Made in the window, with one kind only.
    u.main.update_in(u.cx, |m, w, cx| m.open_rule(None, w, cx));
    u.settle();
    let image = crate::filter::KINDS.iter().position(|k| *k == "テクスチャ").unwrap();
    let chip: &'static str = format!("rule-kind-{image}").leak();
    click(&mut u, chip);
    click(&mut u, "rule-save");
    u.listed(&["A/a.png", "B/c.png"]);
    let id = u.main.read_with(u.cx, |m, _| m.colls.list[0].id);
    assert_eq!(u.main.read_with(u.cx, |m, _| m.colls.list[0].name.clone()), "最近開いたテクスチャ");
    // Changed to folders; the name that was given stays.
    u.main.update_in(u.cx, |m, w, cx| m.open_rule(Some(id), w, cx));
    u.settle();
    click(&mut u, "rule-from-4");
    click(&mut u, "rule-save");
    assert!(u.main.read_with(u.cx, |m, _| m.colls.list[0].rule.as_ref().unwrap().from.is_none() && m.colls.list[0].name == "最近開いたテクスチャ"));
}

#[gpui::test]
fn own_filters_for_materials(cx: &mut TestAppContext) {
    use loom_catalog::{Cond, Look, MyFilter};
    let mut u = ui(cx, &["Tex/a.png", "UE/P.uproject"]);
    unreal(&u.root.clone());
    click(&mut u, "open-ue");
    u.until("read", |m| m.ue_front() && m.ue.shown.len() == 4);
    let shown = |u: &mut Ui| u.main.read_with(u.cx, |m, _| m.ue.shown.len());
    let cond = |look, value: &str| Cond { look, other: false, value: value.into() };
    let mut ids = vec![];
    for c in [cond(Look::Place, "/M/Prop"), cond(Look::Name, "MI_W*")] {
        ids.push(u.main.update(u.cx, |m, cx| {
            let id = m.edit_mine(true, |f| Some(f.put(MyFilter { name: "x".into(), conds: vec![c], ..Default::default() }))).unwrap().unwrap();
            m.look_for_materials(cx);
            cx.notify();
            id
        }));
    }
    u.settle();
    let chip = |id: u64| -> &'static str { format!("ue-mine-{id}").leak() };
    click(&mut u, chip(ids[0]));
    assert_eq!(shown(&mut u), 2);
    // Both have to agree, also with the choice of what is there already.
    click(&mut u, chip(ids[1]));
    assert_eq!(shown(&mut u), 1);
    click(&mut u, "ue-only-2");
    assert_eq!(shown(&mut u), 0);
    // The filters of files know nothing of them.
    assert!(u.main.read_with(u.cx, |m, _| m.mine.list.iter().all(|f| f.name != "x")));
}

#[gpui::test]
fn icons_of_the_user_and_a_tree_that_stays(cx: &mut TestAppContext) {
    let mut u = ui(cx, &["A/B/C/a.txt"]);
    let d = picker::my_folder().unwrap();
    assert!(d.starts_with(u.dir.path()));
    fs::create_dir_all(&d).unwrap();
    image::RgbaImage::from_pixel(8, 8, image::Rgba([200, 10, 20, 255])).save(d.join("b.png")).unwrap();
    fs::write(d.join("note.txt"), "").unwrap();
    u.menu_on(context::On::Items, &["A"]);
    u.pick("color");
    u.main.update(u.cx, |m, cx| m.turn_picker(picker::Page::Mine, cx));
    u.settle();
    u.main.update(u.cx, |m, cx| m.choose_icon(Some(format!("mine:{}", d.join("b.png").display())), cx));
    u.main.update_in(u.cx, |m, w, cx| m.save_picker(w, cx));
    u.settle();
    // A copy is kept, so that the folder can be tidied up.
    assert!(u.main.read_with(u.cx, |m, _| m.folders.icon("A").unwrap().starts_with("image:")));
    u.main.update(u.cx, |m, _| m.set.tree_still = true);
    u.go("A/B/C");
    let open = |u: &mut Ui| u.main.read_with(u.cx, |m, _| m.side.contains(&SideRow::Folder("A/B/C".into())));
    assert!(!open(&mut u));
    u.go("");
    u.main.update(u.cx, |m, _| m.set.tree_still = false);
    u.go("A/B/C");
    assert!(open(&mut u));
}

const ROCK: [&str; 5] = ["T_Rock_D.png", "T_Rock_N.png", "T_Rock_ORM.png", "a.png", "z.txt"];
const SET: &str = "T_Rock\u{1}";

impl Ui<'_> {
    fn chosen(&mut self) -> Vec<String> {
        self.main.read_with(self.cx, |m, _| m.selection())
    }
    fn picked(&mut self) -> Vec<String> {
        self.main.read_with(self.cx, |m, _| m.tabs.cur().selected.iter().cloned().collect())
    }
}

#[gpui::test]
fn textures_are_one_item(cx: &mut TestAppContext) {
    let mut u = ui(cx, &ROCK);
    u.listed(&["a.png", SET, "z.txt"]);
    // What is done to it is done to all of it.
    u.select(&[SET]);
    assert_eq!(u.chosen(), ROCK[..3]);
    assert_eq!(u.main.read_with(u.cx, |m, _| m.tabs.cur().selection_text()), "1 セット・3 枚を選択");
    u.keys("ctrl-shift-c");
    let copied = u.cx.read_from_clipboard().and_then(|c| c.text()).unwrap();
    assert_eq!(copied.lines().count(), 3);
    let p = u.row(0, SET);
    assert!(u.right_click(p).iter().any(|i| i == "fold-set"));
    let ids = u.menu();
    assert!(["rename", "quick", "delete"].iter().all(|i| ids.iter().any(|x| x.0 == *i && x.1)), "{ids:?}");
    u.keys("escape");
    // Unfolded, in the order of what they are.
    u.keys("ctrl-e");
    u.listed(&["a.png", SET, ROCK[0], ROCK[1], ROCK[2], "z.txt"]);
    assert_eq!(u.main.read_with(u.cx, |m, _| (m.tabs.cur().count(), m.role_in(m.tabs.cur(), ROCK[2]))), (3, Some("ORM".into())));
    u.keys("ctrl-a");
    assert_eq!(u.chosen().len(), 5);
    assert_eq!(u.main.read_with(u.cx, |m, _| m.tabs.cur().selection_text()), "1 セット・3 枚、ほか 2 個を選択");
    // One picture is only that one; folded, the set is what is left of it.
    u.select(&[ROCK[1]]);
    assert_eq!(u.chosen(), [ROCK[1]]);
    u.keys("ctrl-e");
    assert_eq!((u.main.read_with(u.cx, |m, _| m.items().len()), u.picked()), (3, vec![SET.to_string()]));
    // Tags of all of them.
    u.main.update(u.cx, |m, _| {
        let v = m.selection().iter().map(|r| m.entries[r].clone()).collect::<Vec<_>>();
        m.marks.add_tag(&v, "x").unwrap();
    });
    assert_eq!(u.tags(ROCK[2]), ["x"]);
    // One by one: the same files are selected.
    click(&mut u, "gather");
    u.listed(&["a.png", ROCK[0], ROCK[1], ROCK[2], "z.txt"]);
    assert_eq!(u.picked(), ROCK[..3]);
    click(&mut u, "gather");
    assert_eq!((u.main.read_with(u.cx, |m, _| m.items().len()), u.picked()), (3, vec![SET.to_string()]));
    // Another folder: all are folded again.
    u.keys("ctrl-e");
    u.main.update(u.cx, |m, cx| m.go("nowhere".into(), cx));
    u.go("");
    u.listed(&["a.png", SET, "z.txt"]);
}

#[gpui::test]
fn a_search_finds_whole_textures(cx: &mut TestAppContext) {
    let mut u = ui(cx, &["A/T_Rock_D.png", "A/T_Rock_N.png", "B/T_Rock_D.png", "B/other.png"]);
    u.keys("ctrl-shift-f");
    u.cx.simulate_input("rock_n");
    u.listed(&["A/T_Rock\u{1}"]);
    u.select(&["A/T_Rock\u{1}"]);
    assert_eq!(u.chosen(), ["A/T_Rock_D.png", "A/T_Rock_N.png"]);
    assert_eq!(u.main.read_with(u.cx, |m, _| m.set("A/T_Rock\u{1}").map(|x| (x.hits, x.parts.len()))), Some((1, 2)));
    // Where it is.
    u.main.update_in(u.cx, |m, w, cx| m.show_in_folder("A/T_Rock_N.png".into(), w, cx));
    u.settle();
    assert_eq!((u.folder(), u.picked()), ("A".into(), vec!["A/T_Rock_N.png".to_string()]));
}

#[gpui::test]
fn the_pictures_of_a_texture_glide(cx: &mut TestAppContext) {
    for tiles in [false, true] {
        let mut u = ui(cx, &ROCK);
        crate::win::EFFECTS.set(true);
        if tiles {
            u.main.update(u.cx, |m, cx| { m.tabs.cur_mut().p.view = ViewMode::Tile; cx.notify() });
        }
        u.select(&[SET]);
        u.settle();
        let key = |u: &mut Ui, r: &str| u.main.read_with(u.cx, |m, _| sets::item_key(m.tabs.cur().id, r));
        let keys = [SET, ROCK[1], "z.txt"].map(|r| key(&mut u, r));
        let at = |u: &mut Ui, n: usize| u.main.read_with(u.cx, |m, _| m.slides.drawn(&keys[n])).unwrap();
        let place = |u: &mut Ui, n: usize| u.main.read_with(u.cx, |m, _| m.slides.place(&keys[n])).map(|b| b.origin);
        let back = |u: &mut Ui| u.main.read_with(u.cx, |m, _| m.going_back(0).len());
        let (own, last) = (place(&mut u, 0).unwrap(), place(&mut u, 2).unwrap());
        // Out of the set, and what is behind it makes room. The places are the final ones at once.
        u.keys("ctrl-e");
        let goal = place(&mut u, 1).unwrap();
        assert!(goal != own && at(&mut u, 1) != goal && place(&mut u, 2) != Some(last) && at(&mut u, 2) != place(&mut u, 2).unwrap());
        // Folded on the way, and unfolded again: nothing is left over.
        u.keys("ctrl-e");
        assert_eq!((back(&mut u), place(&mut u, 2)), (3, Some(last)));
        u.keys("ctrl-e ctrl-e ctrl-e");
        assert_eq!((back(&mut u), place(&mut u, 1)), (0, Some(goal)));
        std::thread::sleep(Duration::from_millis(160));
        u.main.update(u.cx, |_, cx| cx.notify());
        u.settle();
        assert_eq!(at(&mut u, 1), goal);
        assert!(!u.main.update(u.cx, |m, _| m.sets_moving(0)));
        // Switched off in Windows.
        crate::win::EFFECTS.set(false);
        u.main.update(u.cx, |_, cx| cx.notify());
        u.settle();
        u.keys("ctrl-e");
        assert_eq!((back(&mut u), at(&mut u, 2)), (0, last));
    }
}

#[gpui::test]
fn a_texture_gets_another_name(cx: &mut TestAppContext) {
    let mut u = ui(cx, &["T_Rock_D.png", "T_Rock_N_2k.png", "T_Rock_ORM.png", "T_Wall_N_2k.png"]);
    u.tag("T_Rock_ORM.png", "x");
    u.select(&[SET]);
    u.keys("f2");
    // One of the names is taken: Enter does nothing.
    u.cx.simulate_input("T_Wall");
    let plan = u.main.read_with(u.cx, |m, _| m.planned(SET, "T_Wall"));
    assert_eq!(plan.iter().map(|p| (p.new.as_str(), p.bad.is_some())).collect::<Vec<_>>(), [("T_Wall_D.png", false), ("T_Wall_N_2k.png", true), ("T_Wall_ORM.png", false)]);
    u.keys("enter");
    assert!(u.main.read_with(u.cx, |m, _| m.files.renaming.is_some() && !m.busy()));
    u.keys("ctrl-a");
    u.cx.simulate_input("岩");
    u.keys("enter");
    u.listed(&["T_Wall_N_2k.png", "岩\u{1}"]);
    u.until("selected", |m| m.tabs.cur().selected.contains("岩\u{1}"));
    assert_eq!((u.chosen(), u.tags("岩_ORM.png")), (vec!["岩_D.png".to_string(), "岩_N_2k.png".into(), "岩_ORM.png".into()], vec!["x".to_string()]));
    // All of it comes back at once. Unfolded, it stays so.
    u.keys("ctrl-e");
    u.keys("ctrl-z");
    u.listed(&[SET, "T_Rock_D.png", "T_Rock_N_2k.png", "T_Rock_ORM.png", "T_Wall_N_2k.png"]);
    assert_eq!(u.tags("T_Rock_ORM.png"), ["x"]);
}

#[gpui::test]
fn deleting_a_texture_asks(cx: &mut TestAppContext) {
    let mut u = ui(cx, &ROCK);
    u.select(&[SET]);
    u.keys("delete");
    assert!(u.dialog_is(|d| matches!(d, Dialog::Delete { rels, sets: 1 } if rels.len() == 3)));
    u.keys("escape");
    u.listed(&["a.png", SET, "z.txt"]);
    u.keys("delete");
    u.keys("enter");
    u.listed(&["a.png", "z.txt"]);
    u.keys("ctrl-z");
    u.listed(&["a.png", SET, "z.txt"]);
    // One alone goes without a question, and one that is left is an ordinary picture.
    u.select(&[SET]);
    u.keys("ctrl-e");
    u.select(&[ROCK[2]]);
    u.keys("delete");
    u.until("gone", |m| !m.busy() && !m.entries.contains_key(ROCK[2]));
    u.select(&[ROCK[1]]);
    u.keys("delete");
    u.listed(&["a.png", ROCK[0], "z.txt"]);
}

#[gpui::test]
fn a_texture_is_moved_whole(cx: &mut TestAppContext) {
    let mut u = ui(cx, &["D/b.txt", "T_Rock_D.png", "T_Rock_N.png", "T_Rock_ORM.png"]);
    u.select(&[SET]);
    u.keys("ctrl-x");
    assert!(u.main.read_with(u.cx, |m, _| m.is_going(SET)));
    u.go("D");
    u.keys("ctrl-v");
    u.listed(&["D/b.txt", "D/T_Rock\u{1}"]);
    // What came is selected, as one.
    u.until("selected", |m| m.tabs.cur().selected.contains("D/T_Rock\u{1}"));
    u.keys("ctrl-z");
    u.listed(&["D/b.txt"]);
    // Dragged, too, by the row of the set.
    u.go("");
    u.listed(&["D", SET]);
    let (from, to) = (u.row(0, SET), u.row(0, "D"));
    u.drag(from, to, plain());
    assert_eq!(u.main.read_with(u.cx, |m, _| m.carry.as_ref().map(|c| c.paths.len())), Some(3));
    u.drop(to);
    u.listed(&["D"]);
}

#[gpui::test]
fn quick_look_at_a_texture(cx: &mut TestAppContext) {
    let mut u = ui(cx, &ROCK);
    let seen = |u: &mut Ui| u.main.read_with(u.cx, |m, _| m.quick.shown().map(|(f, r)| (f.to_string(), r.to_string())));
    let is = |f: &str, r: &str| Some((f.to_string(), r.to_string()));
    u.select(&[SET]);
    u.keys("space");
    assert_eq!(seen(&mut u), is(SET, ROCK[0]));
    u.keys("down down down");
    assert_eq!(seen(&mut u), is(SET, ROCK[2]));
    u.keys("left");
    assert_eq!(seen(&mut u), is("a.png", "a.png"));
    u.keys("right up right");
    assert_eq!(seen(&mut u), is("z.txt", "z.txt"));
    u.keys("escape");
    // From one of them; the next one is beyond the others.
    u.select(&[SET]);
    u.keys("ctrl-e");
    u.select(&[ROCK[1]]);
    u.keys("space");
    assert_eq!(seen(&mut u), is(ROCK[1], ROCK[1]));
    u.keys("down");
    assert_eq!((seen(&mut u), u.picked()), (is(ROCK[2], ROCK[2]), vec![ROCK[2].to_string()]));
    u.keys("right");
    assert_eq!(seen(&mut u), is("z.txt", "z.txt"));
    u.keys("left");
    assert_eq!(seen(&mut u), is(SET, ROCK[0]));
}

#[gpui::test]
fn quick_look_at_files_of_other_programs(cx: &mut TestAppContext) {
    use loom_viewer::{Event as E, Info};
    let mut u = ui(cx, &["a.psd", "b.ai", "c.pur", "d.txt"]);
    u.select(&["a.psd"]);
    u.keys("space");
    let psd = Info { width: 8, height: 8, ..Default::default() };
    let ai = Info { page: Some([512.0; 2]), pages: 2, ..psd.clone() };
    for info in [psd.clone(), ai, Info { small: true, ..psd }] {
        u.main.update(u.cx, |m, cx| m.quick_hears(&|seq| E::Loaded { seq, info: info.clone() }, cx));
        u.settle();
        assert!(u.cx.debug_bounds("channels").is_some());
        u.keys("right");
    }
    assert!(u.cx.debug_bounds("channels").is_none());
}

#[gpui::test]
fn quick_look_reads_text(cx: &mut TestAppContext) {
    let mut u = ui(cx, &["a.py", "b.blob", "c.dat", "d.sbs"]);
    let dir = u.main.read_with(u.cx, |m, _| m.open.as_ref().unwrap().project.root.clone());
    let long: String = (0..500).map(|i| format!("\tx{i} = 1\n")).collect();
    std::fs::write(dir.join("a.py"), &long).unwrap();
    std::fs::write(dir.join("b.blob"), b"ab\0\0").unwrap();
    std::fs::write(dir.join("c.dat"), "\u{8349}むら").unwrap();
    std::fs::write(dir.join("d.sbs"), "<a/>").unwrap();
    let copied = |u: &mut Ui| {
        u.keys("ctrl-c");
        u.cx.read_from_clipboard().and_then(|c| c.text()).unwrap_or_default()
    };
    let all = |u: &Ui| u.main.read_with(u.cx, |m, _| m.quick.text().map(|t| t.all.clone()));
    u.select(&["a.py"]);
    u.keys("space");
    u.until("the text", |m| m.quick.text().is_some());
    assert!(u.cx.debug_bounds("quick-text").is_some());
    // With nothing selected it is the path that is copied.
    assert!(copied(&mut u).ends_with("a.py"));
    u.keys("ctrl-a");
    assert_eq!(copied(&mut u), long.trim_end_matches('\n'));
    // A line, by three clicks, at the top and after scrolling to the end.
    let b = u.cx.debug_bounds("quick-text").unwrap();
    let click = |u: &mut Ui, p: Point<Pixels>, n| {
        u.cx.simulate_event(MouseDownEvent { position: p, button: MouseButton::Left, click_count: n, modifiers: Default::default(), first_mouse: false });
        u.cx.simulate_event(MouseUpEvent { position: p, button: MouseButton::Left, click_count: n, modifiers: Default::default() });
        u.settle();
    };
    let p = point(b.left() + px(80.0), b.top() + px(4.0));
    click(&mut u, p, 3);
    assert_eq!(copied(&mut u), "\tx0 = 1\n");
    u.keys("down down");
    click(&mut u, p, 3);
    assert_eq!(copied(&mut u), "\tx2 = 1\n");
    u.keys("end");
    click(&mut u, point(p.x, b.bottom() - px(4.0)), 3);
    assert_eq!(copied(&mut u), "\tx499 = 1");
    // Over two lines, and past the end of the first.
    u.keys("home");
    u.cx.simulate_mouse_down(point(b.right() - px(20.0), b.top() + px(4.0)), MouseButton::Left, Modifiers::default());
    u.cx.simulate_mouse_move(point(b.right() - px(20.0), b.top() + px(24.0)), MouseButton::Left, Modifiers::default());
    u.cx.simulate_mouse_up(point(b.right() - px(20.0), b.top() + px(24.0)), MouseButton::Left, Modifiers::default());
    u.settle();
    assert_eq!(copied(&mut u), "\n\tx1 = 1");
    u.keys("right");
    u.cx.run_until_parked();
    assert!(all(&u).is_none() && u.cx.debug_bounds("open-with").is_some());
    u.keys("right");
    u.until("text without a known end", |m| m.quick.text().is_some());
    assert_eq!(all(&u).as_deref(), Some("\u{8349}むら"));
    u.keys("right");
    u.cx.run_until_parked();
    assert!(all(&u).is_none());
}

#[gpui::test]
fn quick_look_goes_through_the_artboards(cx: &mut TestAppContext) {
    use loom_viewer::{Event as E, Info};
    let mut u = ui(cx, &["a.ai", "b.ai"]);
    let page = |u: &mut Ui| u.main.read_with(u.cx, |m, _| m.quick.page());
    let hears = |u: &mut Ui, at, pages| {
        let info = Info { width: 8, height: 8, page: Some([512.0; 2]), at, pages, ..Default::default() };
        u.main.update(u.cx, |m, cx| m.quick_hears(&|seq| E::Loaded { seq, info: info.clone() }, cx));
        u.settle();
    };
    u.select(&["a.ai"]);
    u.keys("space");
    hears(&mut u, 0, 3);
    assert!(u.cx.debug_bounds("pages").is_some());
    u.keys(",");
    assert_eq!(page(&mut u), 2);
    hears(&mut u, 2, 3);
    u.keys(".");
    assert_eq!(page(&mut u), 0);
    hears(&mut u, 0, 3);
    u.keys(".");
    assert_eq!(page(&mut u), 1);
    // Somebody took the others out of the file meanwhile.
    hears(&mut u, 0, 1);
    assert_eq!(page(&mut u), 0);
    assert!(u.cx.debug_bounds("pages").is_none());
    hears(&mut u, 2, 3);
    u.keys("right");
    assert_eq!(page(&mut u), 0);
}

#[gpui::test]
fn quick_look_at_what_moves(cx: &mut TestAppContext) {
    use loom_viewer::{Event as E, Info, Take};
    let mut u = ui(cx, &["a.gif", "b.png"]);
    let now = |u: &mut Ui| u.main.read_with(u.cx, |m, _| m.quick.running());
    let hears = |u: &mut Ui, e: &dyn Fn(u64) -> E| {
        u.main.update(u.cx, |m, cx| m.quick_hears(e, cx));
        u.settle();
    };
    let info = |n| Info { width: 8, height: 8, takes: (n > 1).then(|| Take { start: 1, end: n, moves: (1, n), ..Default::default() }).into_iter().collect(), fps: 10.0, ..Default::default() };
    u.select(&["a.gif"]);
    u.keys("space");
    hears(&mut u, &|seq| E::Loaded { seq, info: info(4) });
    assert_eq!(now(&mut u), (true, 1));
    assert!(u.cx.debug_bounds("film-play").is_some());
    hears(&mut u, &|seq| E::Frame { seq, turn: 0, take: 0, frame: 3, on: true });
    u.keys("p");
    // Said before it heard of that.
    hears(&mut u, &|seq| E::Frame { seq, turn: 0, take: 0, frame: 4, on: true });
    assert_eq!(now(&mut u), (false, 3));
    u.keys(". .");
    assert_eq!(now(&mut u), (false, 1));
    u.keys(",");
    assert_eq!(now(&mut u), (false, 4));
    u.keys("p");
    assert_eq!(now(&mut u), (true, 4));
    // What stands still has nothing to play.
    u.keys("right");
    hears(&mut u, &|seq| E::Loaded { seq, info: info(1) });
    u.keys("p .");
    assert_eq!(now(&mut u), (false, 1));
    assert!(u.cx.debug_bounds("film-play").is_none());
}

#[gpui::test]
fn the_table_of_ends(cx: &mut TestAppContext) {
    let mut u = ui(cx, &["r_D.png", "r_MRA.png", "s_X.png", "s_Y.png"]);
    put(&u.root.join("loom.project.json"), r#"{"mine":1}"#);
    let file = |u: &Ui| fs::read_to_string(u.root.join("loom.project.json")).unwrap();
    u.listed(&["loom.project.json", "r_D.png", "r_MRA.png", "s_X.png", "s_Y.png"]);
    u.keys("ctrl-,");
    let set = |u: &mut Ui, n: usize, text: &str| {
        u.main.update(u.cx, |m, cx| m.setup.as_ref().unwrap().ends[n].input.clone().update(cx, |i, cx| i.set_text(text, cx)));
        u.settle();
    };
    // In two lines: it cannot be saved.
    set(&mut u, 3, "_ORM, _mra, _Height");
    u.main.update(u.cx, |m, cx| m.save_ends(cx));
    assert!(!file(&u).contains("texture_ends"));
    set(&mut u, 3, "_ORM, mra");
    u.main.update(u.cx, |m, cx| m.save_ends(cx));
    u.settle();
    assert!(file(&u).contains("_mra") && file(&u).contains("mine"));
    u.main.update(u.cx, |m, cx| { m.leave_setup(); cx.notify() });
    u.settle();
    u.listed(&["loom.project.json", "r\u{1}", "s_X.png", "s_Y.png"]);
    // Another project has a table of its own, also in the settings that were open before.
    let other = u.dir.path().join("Other");
    put(&other.join("a.txt"), "");
    u.main.update_in(u.cx, |m, w, cx| m.open_project(other, w, cx));
    u.until("other", |m| m.indexed && m.entries.contains_key("a.txt"));
    let first = u.main.read_with(u.cx, |m, cx| m.setup.as_ref().unwrap().ends[3].input.read(cx).text().to_string());
    assert!(!first.contains("mra"), "{first}");
}

#[gpui::test]
fn projects_leave_the_list(cx: &mut TestAppContext) {
    use super::setup::Page;
    let mut u = ui(cx, &["A/a.png", "b.png", "A/m.fbx"]);
    u.tag("b.png", "x");
    u.go("A");
    let (own, shared) = (u.root.clone(), u.root.join("loom.project.json"));
    let other = |i: usize| own.with_file_name(format!("P{i}"));
    (0..12).for_each(|i| put(&other(i).join("c.txt"), ""));
    put(&other(3).join("loom.project.json"), r#"{"name":"Third"}"#);
    let mut window2 = Recent::load();
    (0..12).rev().for_each(|i| window2.push(&other(i)).unwrap());
    window2.push(&own).unwrap();
    fs::rename(other(11), other(99)).unwrap();
    u.keys("ctrl-,");
    u.main.update_in(u.cx, |m, w, cx| {
        m.take_settings(w, cx);
        m.turn_page(Page::General, cx);
        // Typed for the project that will be closed, and never saved.
        m.setup.as_ref().unwrap().name.clone().update(cx, |i, cx| i.set_text("Typed", cx));
    });
    u.until("looked", |m| m.projects.names.len() == 13);
    u.main.read_with(u.cx, |m, _| {
        assert_eq!((m.recent.roots.len(), m.projects.names[&other(3)].as_deref(), m.projects.names[&other(11)].as_deref()), (13, Some("Third"), None));
    });

    // One that is not open: nothing but the list changes, and it comes back to its place.
    let roots = |u: &mut Ui| u.main.read_with(u.cx, |m, _| m.recent.roots.clone());
    let all = roots(&mut u);
    click(&mut u, "unlist-4");
    assert!(!roots(&mut u).contains(&other(3)) && u.note().contains("「Third」を一覧から外しました") && u.main.read_with(u.cx, |m, _| m.open.is_some()));
    // Another window opens something meanwhile.
    window2.push(&other(5)).unwrap();
    assert!(!Recent::load().roots.contains(&other(3)));
    window2.push(&own).unwrap();
    click(&mut u, "unlist-1");
    click(&mut u, "list-again");
    click(&mut u, "list-again");
    assert_eq!(roots(&mut u).iter().collect::<BTreeSet<_>>(), all.iter().collect());
    assert!(u.main.read_with(u.cx, |m, _| m.projects.taken.is_empty()));

    // Not while files are being worked on.
    let root = own.clone();
    u.main.update_in(u.cx, |m, w, cx| {
        m.transfer(vec![root.join("b.png")], "A", true, cx);
        assert!(m.busy());
        m.unlist(&root, w, cx);
        assert!(m.open.is_some() && m.recent.roots.contains(&root) && m.note.as_deref().unwrap().contains("終わってから"));
    });
    u.until("copied", |m| !m.busy());

    // The open one: closed, also its windows, with everything of the user kept.
    u.main.update(u.cx, |m, cx| {
        m.leave_setup();
        m.open_model("A/m.fbx", cx);
    });
    u.settle();
    assert_eq!(shown(&mut u).len(), 1);
    u.main.update_in(u.cx, |m, w, cx| m.open_setup(Some(Page::General), w, cx));
    u.settle();
    click(&mut u, "unlist-0");
    u.main.update(u.cx, |m, cx| {
        assert!(m.open.is_none() && m.entries.is_empty() && m.marks.tags("b.png").next().is_none() && !m.recent.roots.contains(&own) && m.setup_front());
        let x = m.setup.as_ref().unwrap();
        assert!(x.name.read(cx).text().is_empty() && x.excluded.names.is_empty());
        assert!(m.models.is_empty() && !m.quick.is_open());
        m.save_shared(cx);
        m.save_ends(cx);
        m.save_prefs();
    });
    assert!(!shared.exists() && own.join("A/a.png").exists());
    // The cache tells where it belongs.
    u.until("weighed", |m| m.setup.as_ref().unwrap().caches.as_ref().is_some_and(|c| c.iter().any(|c| c.place.as_deref() == Some(&*own))));
    for p in [Page::Project, Page::Sections, Page::Look, Page::Menus, Page::Keys, Page::General] {
        u.main.update(u.cx, |m, cx| m.turn_page(p, cx));
        u.settle();
    }
    click(&mut u, "list-again");
    u.until("open again", |m| m.loaded && m.indexed);
    assert_eq!((u.tags("b.png"), u.folder(), &roots(&mut u)[0]), (vec!["x".to_string()], "A".to_string(), &own));

    // Without the settings: the first screen, with the others to choose from.
    click(&mut u, "unlist-0");
    u.main.update(u.cx, |m, cx| m.close_setup(cx));
    u.settle();
    assert!(u.main.read_with(u.cx, |m, _| m.projects.taken.is_empty()));
    u.keys("ctrl-z ctrl-t f5");
    let first = roots(&mut u)[0].clone();
    click(&mut u, "known-0");
    u.until("the other", |m| m.loaded && m.indexed && m.open.as_ref().is_some_and(|o| o.project.root == first));
}
