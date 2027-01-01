//! Closing the window: Loom ends, or waits.
use super::*;
use crate::settings::Settings;
use crate::tray::{TESTED, Wish};

impl Ui<'_> {
    /// As if the window was closed by the user. Tells whether it goes.
    fn close(&mut self) -> bool {
        let r = self.main.update_in(self.cx, |m, w, cx| m.closing(w, cx));
        self.settle();
        r
    }
    fn closing_asked(&mut self) -> bool {
        self.main.read_with(self.cx, |m, _| matches!(m.dialogs.front(), Some(Dialog::Close { .. })))
    }
    fn icon_says(&mut self) -> Option<String> {
        self.main.read_with(self.cx, |m, _| m.icon_says())
    }
    fn waits(&mut self) -> bool {
        self.main.read_with(self.cx, |m, _| m.is_waiting())
    }
}

fn wish(u: &mut Ui, w: Wish) {
    let Some(Some(tx)) = TESTED.take() else { panic!("no icon") };
    tx.unbounded_send(w).unwrap();
    TESTED.set(Some(Some(tx)));
    u.settle();
}

/// What becomes of the next icon. The one that was there is gone.
fn icon(u: &mut Ui, works: bool) {
    if let Some(Some(tx)) = TESTED.take() {
        tx.unbounded_send(Wish::Lost).unwrap();
        u.settle();
    }
    TESTED.set(Some((!works).then(|| unbounded().0)));
}

#[gpui::test]
fn waiting_and_coming_back(cx: &mut TestAppContext) {
    let mut u = ui(cx, &["A/a.png", "A/m.fbx", "b.png"]);
    icon(&mut u, true);
    assert!(!u.close() && u.closing_asked() && !u.waits());
    // Once is enough, and nothing happens without an answer.
    assert!(!u.close() && u.main.read_with(u.cx, |m, _| m.dialogs.len()) == 1);
    u.keys("escape");
    assert!(!u.waits() && !u.closing_asked());

    u.main.update(u.cx, |m, cx| {
        m.go("A".into(), cx);
        m.open_model("A/m.fbx", cx);
        m.open_pack(None, cx);
    });
    u.settle();
    u.close();
    click(&mut u, "close-hide");
    u.main.read_with(u.cx, |m, _| {
        assert!(m.is_waiting() && m.models.is_empty() && m.pack.is_some() && m.set.closing.is_empty());
        assert_eq!(m.open.as_ref().unwrap().project.load_prefs().tabs, m.tabs.save(), "kept before the wait");
    });
    // What changes meanwhile is seen.
    put(&u.root.join("A/new.png"), "x");
    u.until("seen", |m| m.entries.contains_key("A/new.png"));
    assert!(u.waits());
    wish(&mut u, Wish::Show(None));
    assert!(!u.waits() && u.folder() == "A");
    u.cx.executor().advance_clock(Duration::from_secs(5));
    u.settle();

    // Another start of Loom brings a folder.
    let other = u.root.with_file_name("Other");
    put(&other.join("o.png"), "x");
    icon(&mut u, true);
    u.close();
    u.keys("enter");
    assert!(u.waits());
    wish(&mut u, Wish::Show(Some(other.clone())));
    u.until("the other", |m| !m.is_waiting() && m.loaded && m.open.as_ref().is_some_and(|o| o.project.root == other));
}

#[gpui::test]
fn the_answer_is_kept(cx: &mut TestAppContext) {
    use super::super::setup::Page;
    let mut u = ui(cx, &["a.png"]);
    u.close();
    click(&mut u, "close-keep");
    u.keys("escape");
    assert_eq!(Settings::load().0.closing, "", "not if it is called off");
    icon(&mut u, true);
    u.close();
    click(&mut u, "close-keep");
    click(&mut u, "close-hide");
    assert!(u.waits() && Settings::load().0.closing == "hide");
    wish(&mut u, Wish::Show(None));
    // No question any more. But without an icon nobody would find it again.
    icon(&mut u, false);
    assert!(!u.close() && !u.waits() && !u.closing_asked() && u.note().contains("アイコンを出せない"));
    u.main.update_in(u.cx, |m, w, cx| m.open_setup(Some(Page::General), w, cx));
    u.settle();
    for (id, kept) in [("closing-ask", ""), ("closing-quit", "quit")] {
        click(&mut u, id);
        assert_eq!(Settings::load().0.closing, kept);
    }
    assert!(u.close(), "it may go");
}

#[gpui::test]
fn files_go_on_while_waiting(cx: &mut TestAppContext) {
    let mut u = ui(cx, &["a.txt", "D/a.txt"]);
    icon(&mut u, true);
    u.main.update(u.cx, |m, _| m.packing.set(true));
    u.close();
    click(&mut u, "close-hide");
    assert!(u.waits());
    // To end it has to ask, and for that it has to be seen.
    wish(&mut u, Wish::Quit);
    assert!(!u.waits() && u.main.read_with(u.cx, |m, _| matches!(m.dialogs.front(), Some(Dialog::Quit))));
    u.keys("escape");
    u.main.update(u.cx, |m, _| m.packing.set(false));

    // A question from a copy that goes on.
    icon(&mut u, true);
    u.select(&["a.txt"]);
    u.keys("ctrl-c");
    u.close();
    click(&mut u, "close-hide");
    assert!(u.waits());
    u.main.update(u.cx, |m, cx| m.paste("D", cx));
    u.until("question", |m| !m.dialogs.is_empty());
    assert!(!u.waits());
    u.answer(Choice::Skip);
    u.until("done", |m| !m.busy());

    icon(&mut u, true);
    u.close();
    click(&mut u, "close-hide");
    assert!(u.waits());
    let Some(Some(tx)) = TESTED.take() else { panic!() };
    tx.unbounded_send(Wish::Quit).unwrap();
    u.cx.run_until_parked();
    assert!(u.cx.windows().is_empty());
}

#[gpui::test]
fn the_icon_is_always_there(cx: &mut TestAppContext) {
    TESTED.set(Some(None));
    let mut u = ui(cx, &["a.png"]);
    assert_eq!(u.icon_says().as_deref(), Some("Proj - Loom"), "from the start");
    // It brings the window to the front, and nothing else changes.
    wish(&mut u, Wish::Show(None));
    assert!(!u.waits() && u.main.read_with(u.cx, |m, _| m.open.is_some() && m.dialogs.is_empty()));
    u.close();
    click(&mut u, "close-hide");
    assert!(u.waits());
    wish(&mut u, Wish::Show(None));
    assert!(!u.waits() && u.icon_says().is_some(), "it stays");

    let other = u.root.with_file_name("Other");
    put(&other.join("o.png"), "x");
    u.main.update_in(u.cx, |m, w, cx| m.open_project(other.clone(), w, cx));
    u.until("the other", |m| m.open.as_ref().is_some_and(|o| o.project.root == other));
    assert_eq!(u.icon_says().as_deref(), Some("Other - Loom"));
    u.main.update_in(u.cx, |m, w, cx| m.close_project(w, cx));
    assert_eq!(u.icon_says().as_deref(), Some("Loom"));

    // Lost while nobody sees the window: that comes back.
    u.close();
    click(&mut u, "close-hide");
    wish(&mut u, Wish::Lost);
    assert!(!u.waits() && u.icon_says().is_none());
    TESTED.set(Some(None));
    u.close();
    click(&mut u, "close-hide");
    assert!(u.waits(), "another try");
    wish(&mut u, Wish::Show(None));
    let Some(Some(tx)) = TESTED.take() else { panic!() };
    tx.unbounded_send(Wish::Quit).unwrap();
    u.cx.run_until_parked();
    assert!(u.cx.windows().is_empty(), "nothing to ask");
}

#[gpui::test]
fn the_logo_is_always_there(cx: &mut TestAppContext) {
    let mut u = ui(cx, &["a.png"]);
    let seen = |u: &mut Ui| {
        for (w, h) in [(860.0, 480.0), (1440.0, 900.0)] {
            u.cx.simulate_resize(size(px(w), px(h)));
            u.settle();
            let b = u.cx.debug_bounds("logo").expect("no logo");
            assert!(b.size.width > px(15.0) && b.left() >= px(0.0) && b.right() < px(60.0), "{b:?}");
        }
    };
    for scale in [100, 150] {
        u.main.update_in(u.cx, |m, w, cx| m.restyle(|l| l.scale = scale, w, cx));
        seen(&mut u);
    }
    u.main.update_in(u.cx, |m, w, cx| m.open_setup(None, w, cx));
    seen(&mut u);
    u.main.update_in(u.cx, |m, w, cx| m.close_project(w, cx));
    seen(&mut u);
    u.main.update(u.cx, |m, cx| {
        m.homeless = Some("gone".into());
        cx.notify();
    });
    seen(&mut u);
    u.main.update(u.cx, |m, _| m.homeless = None);
}
