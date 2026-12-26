//! The whole window with keys and mouse, on projects made for the test. No real window, mouse or clipboard is involved.
use super::dialog::{Dialog, Link};
use super::sidebar::SideRow;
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
    cx.update(|w, _| w.activate_window());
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
    assert_eq!(u.main.read_with(u.cx, |m, _| m.tabs.cur().kinds), [1, 2, 1, 0, 0]);
    // Back up on the button, Delete takes the filter off.
    u.keys("up up delete");
    assert_eq!(u.main.read_with(u.cx, |m, _| m.tabs.cur().filter.count()), 0);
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
    u.keys("up enter");
    u.cx.simulate_input("岩");
    u.keys("enter");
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
    assert_eq!(u.main.read_with(u.cx, |m, _| m.context_ids().len()), 2);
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
        m.tabs.cur_mut().p.set_scope(Scope::Folder);
        m.tabs.cur_mut().filters_open = true;
        m.refilter(cx);
    });
    assert_eq!(u.main.read_with(u.cx, |m, _| m.tabs.cur().kinds), [1, 1, 0, 0, 0]);
    put(&u.root.join("new.hda"), "h");
    u.until("counted", |m| m.tabs.cur().kinds == [1, 1, 1, 0, 0]);
    u.main.update(u.cx, |m, _| m.tabs.cur_mut().p.set_scope(Scope::Project));
    u.go("D");
    assert_eq!(u.main.read_with(u.cx, |m, _| m.tabs.cur().kinds), [1, 2, 1, 0, 0]);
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
        self.keys(&"down ".repeat(n + 1));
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
    // A file is shown where it lies.
    let at = u.shelved(0);
    u.click(at, 2);
    assert_eq!((u.folder().as_str(), u.main.read_with(u.cx, |m, _| m.selection())), ("", vec!["c.txt".to_string()]));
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
    assert_eq!(u.on_shelf(), [["A"], ["B"]]);
    u.keys("alt-left");
    assert_eq!(u.on_shelf(), [["B"], ["A"]]);
    // One with something on it asks first, and comes back with all of it.
    u.keys("delete");
    assert!(u.dialog_is(|d| matches!(d, Dialog::DropShelf { .. })));
    u.keys("enter");
    assert_eq!(u.on_shelf(), [["A"]]);
    u.keys("ctrl-z");
    assert_eq!(u.on_shelf(), [["B"], ["A"]]);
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
    assert_eq!(v[0].0, "uncollect");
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
    // No tags, favourites, shelf or collections.
    u.select(&[&rel("top.txt")]);
    u.main.update_in(u.cx, |m, w, cx| w.focus(&m.focus, cx));
    u.keys("t");
    assert!(u.note().contains("タグ"));
    let v = u.menu_of_selection();
    assert!(v.iter().any(|r| r.0 == "rename") && !v.iter().any(|r| ["shelf", "collect", "favorite", "color"].contains(&r.0.as_str())), "{v:?}");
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
    u.main.update_in(u.cx, |m, w, cx| m.open_form(0, w, cx));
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
    u.listed(&["A/B/rock.png", "rock.png"]);
    u.main.update(u.cx, |m, cx| m.set_scope_for_test(Scope::Folder, cx));
    u.listed(&["rock.png"]);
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
    u.main.update(u.cx, |m, cx| m.copy_filter(id, cx));
    assert!(u.main.read_with(u.cx, |m, _| m.mine.list.iter().any(|f| f.name == "岩の絵 のコピー")));
    u.main.update(u.cx, |m, cx| m.delete_filter(id, cx));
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
    u.pick("paint:18336");
    assert_eq!((color(&mut u, "A"), color(&mut u, "A/B")), (Some(0x0047a0), None));
    u.select(&["A"]);
    u.main.update_in(u.cx, |m, w, cx| w.focus(&m.focus, cx));
    u.keys("f2");
    u.cx.simulate_input("Z");
    u.keys("enter");
    u.listed(&["Z", "c.txt"]);
    assert_eq!((color(&mut u, "A"), color(&mut u, "Z")), (None, Some(0x0047a0)));
    u.menu_on(context::On::Color, &["Z"]);
    u.pick("paint:");
    assert_eq!(color(&mut u, "Z"), None);
}
