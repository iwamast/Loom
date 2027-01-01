//! Projects whose folder gets another name or place.
use super::*;

impl Ui<'_> {
    /// Where its folder is remembered. That happens on the side.
    fn noted(&mut self) {
        let f = self.main.read_with(self.cx, |m, _| m.open.as_ref().unwrap().project.pref_dir.with_file_name("place.json"));
        self.until("noted", |_| f.exists());
    }
    fn at(&mut self) -> Option<PathBuf> {
        self.main.read_with(self.cx, |m, _| m.open.as_ref().map(|o| o.project.root.clone()))
    }
    fn opened(&mut self, root: &Path) {
        self.until("opened", |m| m.loaded && m.indexed && m.open.as_ref().is_some_and(|o| o.project.root == root));
    }
    fn start(&mut self, root: &Path) {
        let root = root.to_path_buf();
        self.main.update_in(self.cx, |m, w, cx| m.open_project(root, w, cx));
        self.settle();
    }
    fn asked(&mut self) -> Option<(PathBuf, usize, usize, bool)> {
        self.main.read_with(self.cx, |m, _| match m.dialogs.front() {
            Some(Dialog::Heir { heir, asked, .. }) => Some((heir.from.clone(), heir.marked, heir.found, *asked)),
            _ => None,
        })
    }
}

#[gpui::test]
fn a_rename_is_followed(cx: &mut TestAppContext) {
    let mut u = ui(cx, &["A/a.png", "b.png"]);
    u.tag("b.png", "x");
    u.go("A");
    u.noted();
    let (old, new) = (u.root.clone(), u.root.with_file_name("Renamed"));
    // The old place was seen before.
    u.main.update(u.cx, |m, cx| m.look_for_projects(cx));
    u.until("seen", |m| m.projects.names.values().any(|n| n.is_some()));
    fs::rename(&old, &new).unwrap();
    u.opened(&new);
    assert_eq!((u.tags("b.png"), u.folder()), (vec!["x".to_string()], "A".to_string()));
    assert!(u.note().contains(&format!("前の {} から、タグなどを引き継ぎました", old.display())), "{}", u.note());
    u.main.read_with(u.cx, |m, _| assert_eq!((&m.recent.roots, m.error.as_ref().filter(|e| e.contains("読めません"))), (&vec![new.clone()], None)));
    u.noted();

    // Not while files are being worked on, but right after.
    let newer = old.with_file_name("Newer");
    u.main.update(u.cx, |m, _| m.packing.set(true));
    fs::rename(&new, &newer).unwrap();
    u.until("gone", |m| m.error.as_ref().is_some_and(|e| e.contains("フォルダを読めません")));
    assert_eq!(u.at(), Some(new.clone()));
    u.main.update(u.cx, |m, _| m.packing.set(false));
    u.opened(&newer);
    assert_eq!(u.tags("b.png"), ["x"]);

    // Gone for good: it stays open, and says so.
    u.noted();
    fs::remove_dir_all(&newer).unwrap();
    u.until("gone", |m| m.error.as_ref().is_some_and(|e| e.contains("フォルダを読めません")));
    assert_eq!(u.at(), Some(newer));
}

#[gpui::test]
fn another_place_is_asked_about(cx: &mut TestAppContext) {
    use super::super::setup::Page;
    let mut u = ui(cx, &["A/a.png", "b.png"]);
    u.tag("b.png", "x");
    u.tag("A/a.png", "y");
    u.noted();
    let old = u.root.clone();
    // As after a move to another drive: the same files, with other numbers.
    let new = old.with_file_name("Elsewhere");
    put(&new.join("b.png"), "1");
    u.main.update_in(u.cx, |m, w, cx| m.close_project(w, cx));
    u.settle();
    fs::remove_dir_all(&old).unwrap();

    // The first screen tells that it is gone.
    u.start(&old);
    u.until("lost", |m| m.projects.lost.is_some());
    assert!(u.cx.debug_bounds("lost").is_some() && u.at().is_none());

    u.start(&new);
    u.until("asked", |m| !m.dialogs.is_empty());
    assert_eq!(u.asked(), Some((old.clone(), 2, 1, true)));
    // Put off: nothing is opened, and it asks again.
    u.keys("enter");
    assert!(u.asked().is_some(), "no answer by accident");
    u.keys("escape");
    assert_eq!((u.at(), u.asked()), (None, None));
    u.start(&new);
    u.until("asked", |m| !m.dialogs.is_empty());
    click(&mut u, "heir-no");
    u.opened(&new);
    assert!(u.tags("b.png").is_empty());
    u.noted();
    u.tag("b.png", "own");

    // From the settings after all.
    u.main.update_in(u.cx, |m, w, cx| m.open_setup(Some(Page::General), w, cx));
    u.settle();
    let i = u.main.read_with(u.cx, |m, _| m.recent.roots.iter().position(|r| *r == new).unwrap());
    click(&mut u, ["take-0", "take-1"][i]);
    u.until("list", |m| matches!(m.dialogs.front(), Some(Dialog::Heirs { .. })));
    click(&mut u, "heir-0");
    assert_eq!(u.asked(), Some((old.clone(), 2, 1, false)));
    click(&mut u, "heir-take");
    u.opened(&new);
    assert_eq!(u.tags("b.png"), ["x"]);
    assert!(u.note().contains("pref.old-"), "{}", u.note());
    u.main.read_with(u.cx, |m, _| assert_eq!(m.recent.roots, [new.clone()]));
}

#[gpui::test]
fn the_user_shows_the_way(cx: &mut TestAppContext) {
    let mut u = ui(cx, &["a.png", "b.png", "c.png"]);
    ["a.png", "b.png", "c.png"].iter().for_each(|f| u.tag(f, "x"));
    u.noted();
    let old = u.root.clone();
    let (good, bad) = (old.with_file_name("Good"), old.with_file_name("Bad"));
    ["a.png", "b.png"].iter().for_each(|f| put(&good.join(f), "1"));
    put(&bad.join("z.png"), "1");
    u.main.update_in(u.cx, |m, w, cx| m.close_project(w, cx));
    fs::remove_dir_all(&old).unwrap();
    let pick = |u: &mut Ui, to: &Path| {
        let (heir, to, old) = (clio_catalog::weigh(to, &old), to.to_path_buf(), old.clone());
        u.main.update_in(u.cx, |m, w, cx| m.picked_moved(heir, to, old, w, cx));
        u.settle();
    };
    // The wrong one is asked about first.
    pick(&mut u, &bad);
    assert_eq!(u.asked().map(|a| (a.1, a.2)), Some((3, 0)));
    u.keys("escape");
    assert_eq!(u.at(), None);
    pick(&mut u, &good);
    u.opened(&good);
    assert_eq!((u.tags("a.png"), u.asked()), (vec!["x".to_string()], None));
}
