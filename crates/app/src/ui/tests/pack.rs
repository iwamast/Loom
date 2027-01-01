//! The window in which channels are packed.
use super::*;
use crate::pack::{Idle, Pic, State, Take, file_name};
use crate::ui::pack::{Ask, PackWindow};
use image::{ImageBuffer, Luma, Rgb};

fn grey(p: &Path, v: u8, size: (u32, u32)) {
    fs::create_dir_all(p.parent().unwrap()).unwrap();
    ImageBuffer::from_pixel(size.0, size.1, Luma([v])).save(p).unwrap();
}

/// A project with pictures in two folders, and some beside it.
fn packs(cx: &mut TestAppContext) -> Ui<'_> {
    let mut u = ui(cx, &["a.txt"]);
    let r = u.root.clone();
    for (n, v) in [("A/T_Rock_AO.png", 10), ("A/T_Rock_Roughness.png", 20), ("A/T_Rock_Metallic.png", 30), ("B/T_Wood_AO.png", 40), ("B/T_Wood_Roughness.png", 50)] {
        grey(&r.join(n), v, (8, 4));
    }
    ImageBuffer::from_pixel(8, 4, Rgb([1u8, 2, 3])).save(r.join("A/T_Rock_ORM.png")).unwrap();
    grey(&r.join("A/Square.png"), 5, (4, 4));
    grey(&u.dir.path().join("away/Mask.png"), 77, (8, 4));
    u.until("pictures", |m| m.entries.contains_key("A/Square.png") && m.entries.contains_key("B/T_Wood_Roughness.png") && m.entries.contains_key("A/T_Rock_ORM.png"));
    u
}

fn there<T>(u: &mut Ui, f: impl FnOnce(&mut PackWindow, &mut Window, &mut Context<PackWindow>) -> T) -> T {
    let h = u.main.read_with(u.cx, |m, _| m.pack).expect("no window");
    h.update(u.cx, f).unwrap()
}

fn open(u: &Ui) -> bool {
    u.main.read_with(u.cx, |m, _| m.pack).is_some_and(|h| h.read_with(u.cx, |_, _| ()).is_ok())
}

/// Until nothing is read, looked up or made any more.
fn calm(u: &mut Ui) {
    let t = Instant::now();
    u.settle();
    while there(u, |w, _, _| w.restless()) {
        assert!(t.elapsed() < Duration::from_secs(15), "restless");
        std::thread::sleep(Duration::from_millis(5));
        u.settle();
    }
}

fn open_with(u: &mut Ui, rels: &[&str]) {
    u.main.update(u.cx, |m, cx| m.pack_rels(rels.iter().map(|r| r.to_string()).collect(), cx));
    u.settle();
    calm(u);
}

fn place(u: &mut Ui, id: &'static str) -> Option<Bounds<Pixels>> {
    let h = u.main.read_with(u.cx, |m, _| m.pack).unwrap();
    VisualTestContext::from_window(h.into(), u.cx).debug_bounds(id)
}

fn click(u: &mut Ui, id: &'static str) {
    let at = place(u, id).unwrap_or_else(|| panic!("no {id}")).center();
    let h = u.main.read_with(u.cx, |m, _| m.pack).unwrap();
    VisualTestContext::from_window(h.into(), u.cx).simulate_click(at, Modifiers::default());
    u.settle();
    if open(u) {
        calm(u);
    }
}

fn press(u: &mut Ui, k: &str) {
    let h = u.main.read_with(u.cx, |m, _| m.pack).unwrap();
    VisualTestContext::from_window(h.into(), u.cx).simulate_keystrokes(k);
    u.settle();
    if open(u) {
        calm(u);
    }
}

fn write(u: &mut Ui, t: &str) {
    let h = u.main.read_with(u.cx, |m, _| m.pack).unwrap();
    VisualTestContext::from_window(h.into(), u.cx).simulate_input(t);
    u.settle();
    calm(u);
}

/// Files of the list or of another program, let go over something in the window.
fn drop_on(u: &mut Ui, id: &'static str, files: &[PathBuf]) -> Option<crate::ui::pack::Over> {
    let at = place(u, id).unwrap_or_else(|| panic!("no {id}")).center();
    let h = u.main.read_with(u.cx, |m, _| m.pack).unwrap();
    let mut c = VisualTestContext::from_window(h.into(), u.cx);
    c.simulate_event(FileDropEvent::Entered { position: at, paths: ExternalPaths(files.iter().cloned().collect()) });
    c.simulate_event(FileDropEvent::Pending { position: at });
    c.run_until_parked();
    let over = h.read_with(&c, |w, _| w.over).unwrap();
    c.simulate_event(FileDropEvent::Submit { position: at });
    c.run_until_parked();
    calm(u);
    over
}

fn drag_there(u: &mut Ui, from: &'static str, to: &'static str) {
    let (a, b) = (place(u, from).unwrap().center(), place(u, to).unwrap().center());
    let h = u.main.read_with(u.cx, |m, _| m.pack).unwrap();
    let mut c = VisualTestContext::from_window(h.into(), u.cx);
    c.simulate_mouse_down(a, MouseButton::Left, Modifiers::default());
    for p in [a + point(px(4.0), px(4.0)), b - point(px(1.0), px(0.0)), b] {
        c.simulate_mouse_move(p, MouseButton::Left, Modifiers::default());
        c.run_until_parked();
    }
    c.simulate_mouse_up(b, MouseButton::Left, Modifiers::default());
    c.run_until_parked();
    calm(u);
}

fn rows(u: &mut Ui) -> [String; 4] {
    there(u, |w, _, _| w.plan.job().rows.clone().map(|r| r.pic.map_or(String::new(), |p| file_name(&p))))
}

fn idle(u: &mut Ui) -> Vec<(String, Idle)> {
    there(u, |w, _, _| w.plan.job().idle.iter().map(|i| (file_name(&i.0), i.1)).collect())
}

fn errors(u: &mut Ui) -> Vec<String> {
    there(u, |w, _, cx| w.errors.read(cx).says())
}

fn can(u: &mut Ui) -> bool {
    there(u, |w, _, _| w.can_save())
}

fn pixel(p: &Path) -> Vec<u8> {
    let i = image::open(p).unwrap();
    let n = i.color().channel_count() as usize;
    i.into_bytes()[..n].to_vec()
}

fn files(d: &Path) -> Vec<String> {
    let mut v: Vec<String> = fs::read_dir(d).unwrap().map(|e| e.unwrap().file_name().to_string_lossy().into_owned()).collect();
    v.sort();
    v
}

#[gpui::test]
fn a_set_from_its_menu_to_a_file(cx: &mut TestAppContext) {
    let mut u = packs(cx);
    u.go("A");
    u.until("listed", |m| m.items().len() == 2);
    let at = u.row(0, "A/T_Rock\u{1}");
    u.select(&["A/T_Rock\u{1}"]);
    assert!(u.right_click(at).iter().any(|i| i == "pack"));
    u.pick("pack");
    calm(&mut u);
    assert_eq!((rows(&mut u), idle(&mut u)), (["T_Rock_AO.png", "T_Rock_Roughness.png", "T_Rock_Metallic.png", ""].map(String::from), vec![("T_Rock_ORM.png".into(), Idle::Packed)]));
    click(&mut u, "out-2");
    assert_eq!((errors(&mut u), can(&mut u)), (Vec::<String>::new(), true));
    let before = files(&u.root.join("A"));
    click(&mut u, "value-2");
    press(&mut u, "ctrl-a");
    write(&mut u, "0.5");
    press(&mut u, "enter");
    press(&mut u, "ctrl-s");
    // The name is taken: a number comes behind it, and nothing there is touched.
    let to = u.root.join("A/T_Rock_ORM_1.png");
    assert_eq!((pixel(&to), pixel(&u.root.join("A/T_Rock_ORM.png"))), (vec![10, 20, 128], vec![1, 2, 3]));
    assert_eq!(files(&u.root.join("A")).len(), before.len() + 1);
    assert!(open(&u) && errors(&mut u).is_empty());
    assert_eq!(u.main.read_with(u.cx, |m, _| m.note.clone()), Some("「T_Rock_ORM_1.png」を保存しました".into()));
    u.until("in the list", |m| m.entries.contains_key("A/T_Rock_ORM_1.png"));
    u.go("");
    u.select(&["a.txt"]);
    let at = u.row(0, "a.txt");
    assert!(!u.right_click(at).iter().any(|i| i == "pack"));
}

#[gpui::test]
fn what_is_made_belongs_to_its_set(cx: &mut TestAppContext) {
    let mut u = packs(cx);
    open_with(&mut u, &["B/T_Wood_AO.png", "B/T_Wood_Roughness.png"]);
    click(&mut u, "pack-save");
    u.until("made", |m| m.entries.contains_key("B/T_Wood_ORM.png"));
    assert_eq!(pixel(&u.root.join("B/T_Wood_ORM.png")), [40, 50, 0]);
    u.go("B");
    u.until("one set", |m| m.items().len() == 1);
    assert_eq!(u.main.read_with(u.cx, |m, _| m.tabs.cur().sets.all.values().map(|s| s.parts.len()).collect::<Vec<_>>()), [3]);
}

#[gpui::test]
fn pictures_are_dropped_and_stay_where_they_are(cx: &mut TestAppContext) {
    use crate::ui::pack::Over;
    let mut u = packs(cx);
    u.go("B");
    u.main.update(u.cx, |m, cx| m.open_pack(None, cx));
    u.settle();
    calm(&mut u);
    assert_eq!((rows(&mut u), can(&mut u), errors(&mut u).len()), (Default::default(), false, 0));
    let (root, away) = (u.root.clone(), u.dir.path().join("away/Mask.png"));
    // One on a row, whatever its name; from outside of the project it is saved to the folder on screen.
    assert_eq!(drop_on(&mut u, "pack-field-1", std::slice::from_ref(&away)), Some(Over::Row(1)));
    assert_eq!((rows(&mut u), can(&mut u)), (["", "Mask.png", "", ""].map(String::from), true));
    assert_eq!(there(&mut u, |w, _, _| w.places[0].0.clone()), root.join("B").join("Mask_ORM.png"));
    // Elsewhere, and more than one: by their names, into what is empty.
    let many = ["A/T_Rock_AO.png", "A/T_Rock_Roughness.png", "A/T_Rock_ORM.png", "A/Square.png"].map(|n| root.join(n));
    assert_eq!(drop_on(&mut u, "pack-field-2", &many), Some(Over::All));
    assert_eq!(rows(&mut u), ["T_Rock_AO.png", "Mask.png", "", ""]);
    assert_eq!(idle(&mut u), [("T_Rock_Roughness.png".into(), Idle::Full), ("T_Rock_ORM.png".into(), Idle::Packed), ("Square.png".into(), Idle::Unknown)]);
    // In place of another, which is laid aside.
    drop_on(&mut u, "pack-field-1", &many[1..2]);
    assert_eq!((rows(&mut u)[1].clone(), idle(&mut u).last().unwrap().clone()), ("T_Rock_Roughness.png".into(), ("Mask.png".into(), Idle::Out)));
    // Between rows, and from those aside, where it stays.
    drag_there(&mut u, "pack-field-0", "pack-field-2");
    assert_eq!(rows(&mut u), ["", "T_Rock_Roughness.png", "T_Rock_AO.png", ""]);
    drag_there(&mut u, "idle-1", "pack-field-3");
    assert_eq!((rows(&mut u)[3].clone(), idle(&mut u).len()), ("T_Rock_ORM.png".into(), 4));
    // That one has four channels to choose from, and nobody chooses for the user.
    assert!(there(&mut u, |w, _, _| w.plan.job().alpha) && !can(&mut u));
    assert_eq!(errors(&mut u), ["A：チャンネルを選んでください"]);
    click(&mut u, "take-3-3"); // it has no alpha
    assert!(!can(&mut u));
    click(&mut u, "take-3-2");
    assert!(can(&mut u) && errors(&mut u).is_empty());
    // What is no picture changes nothing and is named.
    put(&root.join("x.psd"), "8BPS");
    assert_eq!(drop_on(&mut u, "pack-field-0", &[root.join("x.psd")]), None);
    assert_eq!((rows(&mut u)[0].clone(), errors(&mut u)), (String::new(), vec!["x.psd は、読めない形式です".into()]));
    // Every one of them is still where it was, and there is nothing new.
    assert!(away.exists() && many.iter().all(|p| p.exists()));
    assert_eq!((files(&root.join("A")).len(), files(&root.join("B")).len()), (5, 2));
    assert!(u.main.read_with(u.cx, |m, _| m.carry.is_none() && m.files.jobs.is_empty()));
}

#[gpui::test]
fn changes_can_be_taken_back(cx: &mut TestAppContext) {
    let mut u = packs(cx);
    open_with(&mut u, &["A/T_Rock_AO.png", "A/T_Rock_Roughness.png", "A/T_Rock_Metallic.png"]);
    let first = there(&mut u, |w, _, _| w.plan.clone());
    click(&mut u, "pack-kind");
    click(&mut u, "kind-1");
    assert_eq!((rows(&mut u), idle(&mut u)), (["T_Rock_AO.png", "T_Rock_Roughness.png", "", ""].map(String::from), vec![("T_Rock_Metallic.png".into(), Idle::NoRow)]));
    click(&mut u, "invert-1");
    click(&mut u, "use-a");
    click(&mut u, "pack-field-0");
    press(&mut u, "delete");
    assert_eq!(rows(&mut u)[0], "");
    click(&mut u, "pack-name");
    press(&mut u, "ctrl-a");
    write(&mut u, "Mine");
    assert_eq!(there(&mut u, |w, _, _| file_name(&w.places[0].0)), "Mine.png");
    // All letters at once, then one step after the other.
    for _ in 0..4 {
        press(&mut u, "ctrl-z");
    }
    assert!(!there(&mut u, |w, _, _| w.plan.job().rows[1].invert));
    press(&mut u, "ctrl-z");
    assert!(there(&mut u, |w, _, _| w.plan == first));
    press(&mut u, "ctrl-z");
    // Others from the menu take the place of these, and that can be taken back, too.
    open_with(&mut u, &["B/T_Wood_AO.png"]);
    assert_eq!(rows(&mut u), ["T_Wood_AO.png", "", "", ""]);
    press(&mut u, "escape"); // out of the box
    press(&mut u, "ctrl-z");
    assert!(there(&mut u, |w, _, _| w.plan == first));
    // Free: what is in each row, and the end of the name.
    click(&mut u, "pack-kind");
    click(&mut u, "kind-2");
    assert!(place(&mut u, "pack-end").is_some());
    click(&mut u, "holds-b");
    click(&mut u, "holds-Specular");
    assert_eq!(there(&mut u, |w, _, _| (w.plan.job().rows[2].holds.name(), w.plan.end.clone())), ("Specular", "_ORM".into()));
    press(&mut u, "escape");
    assert!(!open(&u));
}

#[gpui::test]
fn in_place_of_a_file(cx: &mut TestAppContext) {
    let mut u = packs(cx);
    let old = u.root.join("A/T_Rock_ORM.png");
    open_with(&mut u, &["A/T_Rock_AO.png", "A/T_Rock_Roughness.png", "A/T_Rock_Metallic.png"]);
    assert!(place(&mut u, "pack-replace").is_some());
    click(&mut u, "pack-replace");
    click(&mut u, "pack-save");
    assert_eq!((there(&mut u, |w, _, _| w.ask), pixel(&old)), (Some(Ask::Replace), vec![1, 2, 3]));
    click(&mut u, "pack-no");
    assert_eq!((there(&mut u, |w, _, _| w.ask), pixel(&old)), (None, vec![1, 2, 3]));
    click(&mut u, "pack-save");
    // It was changed after that question: it stays.
    ImageBuffer::from_pixel(8, 4, Rgb([7u8, 8, 9])).save(&old).unwrap();
    fs::OpenOptions::new().write(true).open(&old).unwrap().set_len(fs::metadata(&old).unwrap().len() + 1).unwrap();
    click(&mut u, "pack-yes");
    assert_eq!((pixel(&old), errors(&mut u)), (vec![7, 8, 9], vec!["同じ名前のファイルが、確認の後に変わりました".into()]));
    click(&mut u, "pack-save");
    click(&mut u, "pack-yes");
    assert_eq!((pixel(&old), files(&u.root.join("A")).len(), errors(&mut u).len()), (vec![10, 20, 30], 5, 0));
    // One that is in use can never be the one that goes.
    open_with(&mut u, &["A/T_Rock_ORM.png"]);
    drag_there(&mut u, "idle-0", "pack-field-0");
    click(&mut u, "take-0-1");
    there(&mut u, |w, window, cx| w.test_change(window, cx, |p| p.job_mut().replace = true));
    calm(&mut u);
    assert!(can(&mut u));
    click(&mut u, "pack-save");
    assert_eq!((there(&mut u, |w, _, _| w.ask), pixel(&old), pixel(&u.root.join("A/T_Rock_ORM_1.png"))), (None, vec![10, 20, 30], vec![20, 255, 0]));
}

#[gpui::test]
fn many_sets(cx: &mut TestAppContext) {
    let mut u = packs(cx);
    grey(&u.root.join("C/T_Odd_AO.png"), 1, (8, 4));
    grey(&u.root.join("C/T_Odd_Roughness.png"), 1, (4, 4));
    u.until("more", |m| m.entries.contains_key("C/T_Odd_Roughness.png"));
    open_with(&mut u, &["A/T_Rock_AO.png", "A/T_Rock_Roughness.png", "A/T_Rock_Metallic.png", "B/T_Wood_AO.png", "B/T_Wood_Roughness.png", "C/T_Odd_AO.png", "C/T_Odd_Roughness.png"]);
    let states = |u: &mut Ui| there(u, |w, _, _| w.states.clone());
    assert!(matches!(&states(&mut u)[..], [State::Good, State::Lacks(a), State::Bad(b)] if a == "Metallic なし" && b == "縦横の比が違う 4×4"), "{:?}", states(&mut u));
    assert_eq!(errors(&mut u), ["T_Odd：G の縦横の比が違います"]);
    // Only what is wrong; and one is set right.
    click(&mut u, "only-bad");
    assert!(place(&mut u, "set-2").is_some());
    click(&mut u, "only-bad");
    click(&mut u, "set-1");
    let metal = u.root.join("A/T_Rock_Metallic.png");
    drop_on(&mut u, "pack-field-2", &[metal]);
    assert_eq!((states(&mut u)[1].clone(), there(&mut u, |w, _, _| w.plan.at)), (State::Good, 1));
    click(&mut u, "tick-0");
    click(&mut u, "pack-save");
    assert_eq!((pixel(&u.root.join("B/T_Wood_ORM.png")), files(&u.root.join("A")).len(), files(&u.root.join("C")).len()), (vec![40, 50, 30], 5, 2));
    click(&mut u, "tick-0");
    click(&mut u, "pack-save");
    assert_eq!(files(&u.root.join("B")), ["T_Wood_AO.png", "T_Wood_ORM.png", "T_Wood_ORM_1.png", "T_Wood_Roughness.png"]);
    assert_eq!(u.main.read_with(u.cx, |m, _| m.note.clone()), Some("2 枚を保存しました".into()));
    // One of them cannot be read any more: the others are made, and it is named.
    fs::write(u.root.join("B/T_Wood_AO.png"), "broken").unwrap();
    click(&mut u, "pack-save");
    assert_eq!(files(&u.root.join("A")).len(), 7);
    assert!(errors(&mut u).contains(&"T_Wood：R の画像を読めません".to_string()), "{:?}", errors(&mut u));
}

#[gpui::test]
fn stopped_halfway(cx: &mut TestAppContext) {
    let mut u = packs(cx);
    open_with(&mut u, &["A/T_Rock_AO.png", "A/T_Rock_Roughness.png", "B/T_Wood_AO.png", "B/T_Wood_Roughness.png"]);
    // While it is at work the project stays, and so does the window until it is said.
    there(&mut u, |w, window, cx| w.save(false, window, cx));
    there(&mut u, |w, _, _| w.test_halt());
    assert!(u.main.read_with(u.cx, |m, _| m.packing.get()));
    let root = u.root.clone();
    u.main.update_in(u.cx, |m, w, cx| {
        m.open_project(root.clone(), w, cx);
        assert_eq!(m.note.as_deref(), Some(crate::ui::words::PACK_FIRST_SWITCH));
        m.unlist(&root, w, cx);
        assert_eq!(m.note.as_deref(), Some(crate::ui::words::PACK_FIRST_UNLIST));
        assert!(!m.may_close(w, cx) && matches!(m.dialogs.front(), Some(Dialog::Quit)));
        m.close_dialog(w, cx);
    });
    let h = u.main.read_with(u.cx, |m, _| m.pack).unwrap();
    assert!(!h.update(u.cx, |w, _, cx| w.test_may_close(cx)).unwrap());
    calm(&mut u);
    // Nothing of it is left.
    assert_eq!((files(&u.root.join("A")).len(), files(&u.root.join("B")).len()), (5, 2));
    assert!(u.main.read_with(u.cx, |m, _| !m.packing.get() && m.note.as_deref() == Some("中止しました。保存したもの 0 枚")));
    assert!(open(&u) && there(&mut u, |w, _, _| w.ask.is_none()));
    // Stop and close.
    there(&mut u, |w, window, cx| {
        w.save(false, window, cx);
        w.test_halt();
        w.test_stop_and_close(window, cx);
    });
    u.until("closed", |m| !m.packing.get());
    assert!(!open(&u));
    // The window goes with its project.
    open_with(&mut u, &["A/T_Rock_AO.png"]);
    u.main.update_in(u.cx, |m, w, cx| m.close_project(w, cx));
    u.settle();
    assert!(u.main.read_with(u.cx, |m, _| m.pack.is_none()));
}

#[gpui::test]
fn files_change_under_it(cx: &mut TestAppContext) {
    let mut u = packs(cx);
    let p = u.root.join("A/T_Rock_AO.png");
    open_with(&mut u, &["A/T_Rock_AO.png"]);
    assert!(there(&mut u, |w, _, _| matches!(w.pics.get(&p), Some(Pic::Ready(i)) if i.size == (8, 4))));
    // A colour by now: somebody has to say which channel.
    ImageBuffer::from_pixel(16, 4, Rgb([1u8, 2, 3])).save(&p).unwrap();
    there(&mut u, |w, window, cx| w.test_look_again(window, cx));
    std::thread::sleep(Duration::from_millis(30));
    calm(&mut u);
    u.until("read again", |_| true);
    assert_eq!(errors(&mut u), ["R：チャンネルを選んでください"]);
    there(&mut u, |w, window, cx| w.test_change(window, cx, |p| p.job_mut().rows[0].take = Some(Take::B)));
    calm(&mut u);
    assert!(can(&mut u));
    fs::remove_file(&p).unwrap();
    there(&mut u, |w, window, cx| w.test_look_again(window, cx));
    std::thread::sleep(Duration::from_millis(30));
    calm(&mut u);
    assert_eq!(errors(&mut u), ["R：画像を読めません"]);
    // A place that is not there.
    there(&mut u, |w, window, cx| w.test_change(window, cx, |p| p.job_mut().dir = Some(r"C:\no such folder".into())));
    calm(&mut u);
    assert_eq!(errors(&mut u), ["R：画像を読めません", "場所が見つかりません"]);
}

#[gpui::test]
fn the_program_ends_after_it_was_stopped(cx: &mut TestAppContext) {
    let mut u = packs(cx);
    open_with(&mut u, &["A/T_Rock_AO.png"]);
    there(&mut u, |w, window, cx| w.save(false, window, cx));
    u.main.update_in(u.cx, |m, w, cx| {
        assert!(!m.may_close(w, cx));
        m.quit_after_cancel(w, cx);
    });
    let t = Instant::now();
    // The test itself still holds what takes the other window along.
    let home = u.main.read_with(u.cx, |m, _| m.home);
    while u.cx.windows().contains(&home) {
        assert!(t.elapsed() < Duration::from_secs(15), "still open");
        std::thread::sleep(Duration::from_millis(5));
        u.cx.executor().run_until_parked();
    }
    assert_eq!(files(&u.root.join("A")).len(), 5);
}
