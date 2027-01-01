//! The shelf below the title bar: tabs with short cuts to folders and files of the project.
use super::slides::Way;
use super::tabs::Middle;
use super::context::On;
use super::dialog::Link;
use super::drop::Carry;
use super::files::Back;
use super::frame::{Drag, MARGIN, icon_button, text, tip};
use super::splits::{PARTS, Spot};
use super::sidebar::SideRow;
use super::places::Trouble;
use super::*;
use loom_catalog::{BAR, Place, ROOT, ShelfItem, is_bar, is_program, outside};

const STRIP: f32 = 27.0;
/// Where the things are, and one of them: 4 are left free above and below.
const BODY: f32 = 70.0;
const ITEM: f32 = 62.0;
/// In a window lower than this the shelf is by so much lower, or hardly a row of the list would be left.
const LOW: f32 = 420.0;
const LESS: f32 = 16.0;
/// The shelf folds itself up where a pane would show fewer rows of a list than this, and comes back once there is
/// this much more room, so that it never flickers.
const ROWS: f32 = 3.0;
const SPARE: f32 = 14.0;
/// The heads of the list.
const HEADS: f32 = 32.0;

/// Where the height is not enough for the shelf. What the user chose is in the layout, and stays.
#[derive(Default)]
struct Fold {
    on: bool,
    /// The user wants to see it all the same, until the window is this high no more.
    but: Option<f32>,
    height: f32,
    /// How high the window was when the panes were drawn, then for each of them the room for rows if the shelf were
    /// folded, and the pane's share of the height.
    seen: (f32, Vec<(f32, f32)>),
}

/// `rooms` are for a folded shelf that would take `body`.
fn folds(now: bool, rooms: impl Iterator<Item = (f32, f32)>, body: f32, row: f32) -> bool {
    let least = ROWS * row + if now { SPARE } else { 0.0 };
    rooms.map(|(room, share)| room - body * share).any(|r| r < least)
}

pub(super) struct Shelf {
    /// `ShelfTab` or `ShelfItem`: what the keyboard is at.
    pub at: Option<SideRow>,
    pub focus: FocusHandle,
    pub press: Option<(Point<Pixels>, u64, String)>,
    /// For each part of the shelf: how far it is scrolled, and where it was drawn.
    scroll: [ScrollHandle; PARTS],
    pub tab_scroll: [ScrollHandle; PARTS],
    body: [Rc<Cell<Bounds<Pixels>>>; PARTS],
    part_at: [Rc<Cell<Bounds<Pixels>>>; PARTS],
    /// The window is so low that the shelf takes less.
    pub low: bool,
    fold: Fold,
    /// The dragged tab changed places and has not been drawn there yet.
    moved: bool,
    /// The other part that the dragged tab is over, the place there, and where to draw a line for it.
    pub tab_to: Option<(usize, usize, Pixels)>,
    /// Where the tab was pressed.
    tab_from: Point<Pixels>,
    /// The edge that is dragged, where that began, and how wide the part left of it was.
    pub held: Option<(usize, Pixels, f32)>,
    /// The part and the side of the button that was pressed last.
    pushed: Option<(usize, bool, std::time::Instant)>,
    /// For each part: when another shelf came, and from which side.
    pub came: [Option<(std::time::Instant, f32)>; PARTS],
}

pub(super) const ONLY: &str = "プロジェクトの外から置けるのは、登録した外部フォルダの中のものと、アプリ（.exe）・ショートカット（.lnk）だけです";

/// The path that everything else knows the thing by: the project's own folder has none.
pub(super) fn real(path: &str) -> &str {
    if path == ROOT { "" } else { path }
}

impl Shelf {
    pub fn new(cx: &mut Context<Main>) -> Self {
        Self { at: None, focus: cx.focus_handle(), press: None, scroll: Default::default(), tab_scroll: Default::default(), body: Default::default(), part_at: Default::default(), low: false, fold: Fold::default(), moved: false, tab_to: None, tab_from: Point::default(), held: None, pushed: None, came: Default::default() }
    }

    pub fn see_window(&mut self, height: f32) {
        self.low = height < LOW;
    }

    /// Of the window.
    pub fn height(&self) -> f32 {
        self.fold.height
    }

    /// The parts are others now.
    pub fn reset_scroll(&mut self) {
        (self.scroll, self.tab_scroll) = Default::default();
    }
}

pub(super) fn tab_key(part: usize, tab: u64) -> String {
    format!("shelf {part} {tab}")
}

/// The light layer below the tab of the shelf that is shown.
pub(super) fn front_key(part: usize) -> String {
    format!("shelf-front {part}")
}

fn item_key(part: usize, tab: u64, path: &str) -> String {
    format!("item {part} {tab} {path}")
}

/// How long the place of a button that has just gone takes clicks.
const LATE: std::time::Duration = std::time::Duration::from_millis(700);

/// Whether there is more on the left and on the right.
fn hidden_sides(h: &ScrollHandle) -> (bool, bool) {
    let (off, most) = (-h.offset().x, h.max_offset().x);
    (off > px(0.5), off < most - px(0.5))
}

/// Of something on the shelf.
fn width_of(path: &str) -> f32 {
    if !is_bar(path) { 66.0 } else if path.starts_with(BAR) { 11.0 } else { 18.0 }
}

impl Main {
    /// Height that the shelf takes from the rest.
    fn body_h(&self) -> f32 {
        if self.shelf.low { BODY - LESS } else { BODY }
    }

    /// Whether what is on the shelf can be seen.
    pub(super) fn shelf_open(&self) -> bool {
        self.layout.shelf_open && (!self.shelf.fold.on || self.shelf.fold.but.is_some())
    }

    pub(super) fn unfold_shelf(&mut self) {
        self.layout.shelf_open = true;
        if self.shelf.fold.on {
            self.shelf.fold.but = Some(self.shelf.fold.height);
        }
    }

    pub(super) fn turn_shelf_panel(&mut self) {
        if !self.shelf_open() {
            self.unfold_shelf();
        } else if self.shelf.fold.on {
            self.shelf.fold.but = None;
        } else {
            self.layout.shelf_open = false;
        }
    }

    fn fits(&self) -> bool {
        let f = &self.shelf.fold;
        !folds(f.on, f.seen.1.iter().map(|(room, share)| (room + (f.height - f.seen.0) * share, *share)), self.body_h(), th().list_row)
    }

    /// Before drawing: with what is known from the last time, so that nothing jumps while the window is resized.
    pub(super) fn fold_shelf(&mut self, height: f32) {
        self.shelf.see_window(height);
        self.shelf.fold.height = height;
        self.shelf.fold.but.take_if(|h| *h != height);
        self.shelf.fold.on = !self.fits();
    }

    /// After the panes were drawn. Something else than the height may have changed.
    pub(super) fn see_rooms(&mut self, window: &Window) {
        if self.setup_front() || self.arranging || self.open.is_none() {
            return;
        }
        let (t, body) = (self.tabs.tab(), if self.shelf_open() { self.body_h() } else { 0.0 });
        let rooms = (0..t.panes.len()).map(|i| {
            let share = match (t.vertical && t.panes.len() > 1, i) {
                (false, _) => 1.0,
                (true, 0) => t.ratio,
                _ => 1.0 - t.ratio,
            };
            (f32::from(self.pane_at[i].get().size.height) / th().scale - HEADS + body * share, share)
        }).collect();
        self.shelf.fold.seen = (self.shelf.fold.height, rooms);
        if self.fits() == self.shelf.fold.on {
            window.request_animation_frame();
        }
    }

    fn item_h(&self) -> f32 {
        self.body_h() - BODY + ITEM
    }

    pub(super) fn shelf_h(&self) -> f32 {
        if self.open.is_none() { 0.0 } else { MARGIN + STRIP + if self.shelf_open() { self.body_h() } else { 0.0 } }
    }

    /// The shelf on screen in the part used last.
    pub(super) fn shelf_tab(&self) -> Option<u64> {
        self.shown_shelf(self.part())
    }

    /// `at`: place in the tab; far off for the end.
    pub(super) fn add_to_shelf(&mut self, rels: &[String], tab: Option<u64>, at: usize, cx: &mut Context<Self>) {
        let all = rels;
        let rels: Vec<String> = all.iter().filter(|r| !outside(r) || is_program(r) || self.can_link(r)).cloned().collect();
        if self.learn(&rels, cx, move |m, v, cx| m.add_to_shelf(&v, tab, at, cx)) {
            return;
        }
        let v: Vec<Place> = rels.iter().filter_map(|r| match r.as_str() {
            "" => Some(Place::at(ROOT)),
            r if outside(r) && is_program(r) => Some(Place::at(r)),
            r => self.entry(r).map(Place::of),
        }).collect();
        if v.is_empty() {
            self.note = Some(if all.iter().any(|r| outside(r)) { ONLY } else { "シェルフに置くフォルダやファイルを選んでください" }.into());
            return cx.notify();
        }
        let tab = tab.or(self.shelf_for_new()).unwrap_or(0);
        let r = self.shelves.edit(|s| s.add(tab, at, &v));
        if let Some((id, n)) = self.kept(r, cx) {
            self.show_shelf(id);
            self.note = Some(format!("シェルフ「{}」に {n} 件を追加しました", self.shelves.tab(id).map_or("", |t| t.name.as_str())));
        } else if self.error.is_none() {
            self.show_shelf(tab);
            self.note = Some(format!("シェルフ「{}」にもうあります", self.shelves.tab(tab).map_or("", |t| t.name.as_str())));
        }
    }

    /// What it is called on the shelf.
    pub(super) fn shelf_label(&self, i: &ShelfItem) -> String {
        if i.place.path == ROOT && i.name.is_none() { self.place_name("") } else { i.label().to_string() }
    }

    pub(super) fn pick_apps(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let hwnd = self.hwnd;
        let job = cx.background_executor().spawn(async move { win::pick_files(hwnd, "シェルフに置くアプリやショートカットを選ぶ", Some(win::PROGRAMS)) });
        cx.spawn_in(window, async move |this, cx| {
            let v = job.await;
            let _ = this.update(cx, |m, cx| {
                if let Some(o) = m.open.as_ref().filter(|_| !v.is_empty()) {
                    let v: Vec<_> = v.iter().map(|p| o.project.rel(p)).collect();
                    m.add_to_shelf(&v, None, usize::MAX, cx)
                }
            });
        })
        .detach();
    }

    pub(super) fn pick_for_shelf(&mut self, files: bool, window: &mut Window, cx: &mut Context<Self>) {
        let prompt = if files { "シェルフに置くファイルを選ぶ" } else { "シェルフに置くフォルダを選ぶ" };
        let rx = cx.prompt_for_paths(PathPromptOptions { files, directories: !files, multiple: true, prompt: Some(prompt.into()) });
        cx.spawn_in(window, async move |this, cx| {
            if let Ok(Ok(Some(p))) = rx.await {
                let _ = this.update(cx, |m, cx| {
                    let Some(o) = &m.open else { return };
                    let v: Vec<_> = p.iter().map(|p| o.project.rel(p)).collect();
                    m.add_to_shelf(&v, None, usize::MAX, cx)
                });
            }
        })
        .detach();
    }

    pub(super) fn new_shelf(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.tidy_splits();
        let r = self.shelves.edit(|s| Some(s.add_tab()));
        if let Some(id) = self.kept(r, cx) {
            self.open_in(self.part(), id);
            self.start_naming(SideRow::ShelfTab(id), window, cx);
        }
    }

    /// Away for good, but for Ctrl+Z.
    pub(super) fn drop_shelf(&mut self, id: u64, cx: &mut Context<Self>) {
        let open = self.open_places(id);
        let r = self.shelves.edit(|s| {
            let at = s.tabs.iter().position(|t| t.id == id)?;
            Some((at, s.tabs.remove(at)))
        });
        if let Some((at, tab)) = self.kept(r, cx) {
            self.shelf.at = None;
            open.iter().for_each(|&(p, i)| {
                self.prefs.shelves[p].open.remove(i);
            });
            self.tidy_splits();
            self.took(format!("シェルフ「{}」の削除", tab.name), Back::ShelfTab { at, tab, open });
        }
    }

    pub(super) fn unshelve(&mut self, tab: u64, path: &str, cx: &mut Context<Self>) {
        let r = self.shelves.edit(|s| s.remove(tab, path));
        if let Some((at, item)) = self.kept(r, cx) {
            self.took(format!("「{}」をシェルフから外す", self.shelf_label(&item)), Back::Shelf { tab, at, item });
        }
    }

    /// Before `before` on that tab, or at the end of the current one. `kind`: `BAR` or `GAP`.
    pub(super) fn add_bar(&mut self, tab: Option<u64>, before: &str, kind: &str, window: &mut Window, cx: &mut Context<Self>) {
        let tab = tab.or(self.shelf_for_new()).unwrap_or(0);
        let r = self.shelves.edit(|s| {
            let at = s.tab(tab).and_then(|t| t.items.iter().position(|i| i.place.path == before)).unwrap_or(usize::MAX);
            s.add_bar(tab, at, kind)
        });
        if let Some((tab, path)) = self.kept(r, cx) {
            self.show_shelf(tab);
            self.shelf.at = Some(SideRow::ShelfItem(tab, path));
            window.focus(&self.shelf.focus, cx);
            self.shelf_reveal();
        }
    }

    pub(super) fn turn_bar(&mut self, tab: u64, path: &str, cx: &mut Context<Self>) {
        let r = self.shelves.edit(|s| s.turn_bar(tab, path));
        if let Some(new) = self.kept(r, cx) {
            self.shelf.at = Some(SideRow::ShelfItem(tab, new));
        }
    }

    pub(super) fn nudge_shelved(&mut self, tab: u64, path: &str, by: isize, cx: &mut Context<Self>) {
        let r = self.shelves.edit(|s| {
            let v = &s.tab(tab)?.items;
            let i = v.iter().position(|x| x.place.path == path)?;
            let to = i.checked_add_signed(by).filter(|n| *n < v.len())?;
            s.move_item(tab, path, tab, if by > 0 { to + 1 } else { to })
        });
        self.kept(r, cx);
        self.shelf.at = Some(SideRow::ShelfItem(tab, path.into()));
        self.shelf_reveal();
    }

    fn shelf_reveal(&self) {
        if let Some(SideRow::ShelfItem(tab, p)) = &self.shelf.at {
            if let Some(i) = self.shelves.tab(*tab).and_then(|t| t.items.iter().position(|x| x.place.path == *p)) {
                self.shelf.scroll[self.part()].scroll_to_item(i);
            }
        }
    }

    pub(super) fn open_shelved(&mut self, tab: u64, path: String, window: &mut Window, cx: &mut Context<Self>) {
        if is_bar(&path) {
            return;
        }
        window.focus(&self.focus, cx);
        self.open_link(Link::Shelf(tab), path, window, cx);
    }

    #[cfg(test)]
    pub(super) fn forget_programs(&mut self) {
        self.outside.look_again();
    }

    #[cfg(test)]
    pub(super) fn shelf_left(&self) -> Pixels {
        self.shelf_left_of(self.part())
    }

    #[cfg(test)]
    pub(super) fn shelf_left_of(&self, p: usize) -> Pixels {
        self.shelf.body[p].get().left()
    }

    #[cfg(test)]
    pub(super) fn part_place(&self, p: usize) -> Bounds<Pixels> {
        self.shelf.part_at[p].get()
    }

    #[cfg(test)]
    pub(super) fn shelf_tab_at(&self, i: usize) -> Point<Pixels> {
        self.shelf_tab_in(self.part(), i)
    }

    #[cfg(test)]
    pub(super) fn shelf_tab_in(&self, p: usize, i: usize) -> Point<Pixels> {
        // Left of the cross.
        let b = self.shelf.tab_scroll[p].bounds_for_item(i).unwrap();
        point(b.left() + px(8.0), b.center().y)
    }

    // ---- keyboard ----

    /// Goes to the shelf, where it was before or to its first item.
    pub(super) fn enter_shelf(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let tab = self.shelf_tab().unwrap_or(0);
        let ok = self.shelf.at.as_ref().is_some_and(|r| match r {
            SideRow::ShelfTab(i) => *i == tab || *i == 0,
            SideRow::ShelfItem(i, p) => *i == tab && self.shelves.tab(tab).is_some_and(|t| t.items.iter().any(|x| x.place.path == *p)),
            _ => false,
        });
        if !ok || !self.shelf_open() {
            let first = self.shelves.tab(tab).and_then(|t| t.items.first()).filter(|_| self.shelf_open());
            self.shelf.at = Some(first.map_or(SideRow::ShelfTab(tab), |i| SideRow::ShelfItem(tab, i.place.path.clone())));
        }
        window.focus(&self.shelf.focus, cx);
        cx.notify();
    }

    fn leave_shelf(&mut self, back: bool, window: &mut Window, cx: &mut Context<Self>) {
        if back { self.enter_side(window, cx) } else { window.focus(&self.focus, cx) }
        cx.notify();
    }

    pub(super) fn shelf_key(&mut self, e: &KeyDownEvent, cmd: Option<&'static crate::keys::Command>, window: &mut Window, cx: &mut Context<Self>) -> bool {
        let (k, m) = (e.keystroke.key.as_str(), e.keystroke.modifiers);
        let moves = m.alt && ["left", "right"].contains(&k);
        if m.control && ["z", "y"].contains(&k) || cmd.is_some_and(|c| c.anywhere) && !moves {
            return false;
        }
        cx.stop_propagation();
        let at = self.shelf.at.clone();
        let (Some(at), false) = (at, k == "escape" || k == "tab") else {
            self.leave_shelf(k == "tab" && m.shift, window, cx);
            return true;
        };
        let by: isize = if k == "left" { -1 } else { 1 };
        let part = self.part();
        match (k, &at) {
            ("left" | "right", SideRow::ShelfEdge(i)) => self.step_part_edge(*i, by as f32, window, cx),
            ("up" | "down" | "enter", SideRow::ShelfEdge(_)) => self.shelf.at = Some(SideRow::ShelfTab(self.shelf_tab().unwrap_or(0))),
            // The "+" behind the tabs has no number of its own.
            ("enter" | "down", SideRow::ShelfTab(0)) => {
                let b = self.shelf.part_at[part].get();
                self.open_context(On::Saved, vec![], b.origin + point(s(40.0), s(STRIP)), window, cx);
            }
            ("left" | "right", SideRow::ShelfItem(tab, p)) => {
                let Some(t) = self.shelves.tab(*tab) else { return true };
                let Some(i) = t.items.iter().position(|x| x.place.path == *p) else { return true };
                let Some(to) = i.checked_add_signed(by).filter(|n| *n < t.items.len()) else { return true };
                if m.alt {
                    let (tab, p) = (*tab, p.clone());
                    self.nudge_shelved(tab, &p, by, cx);
                } else {
                    self.shelf.at = Some(SideRow::ShelfItem(*tab, t.items[to].place.path.clone()));
                    self.shelf_reveal();
                }
            }
            ("left" | "right", SideRow::ShelfTab(id)) => {
                let (id, open) = (*id, self.open_shelves(part));
                let i = open.iter().position(|t| *t == id).unwrap_or(open.len());
                let to = i.checked_add_signed(by);
                if m.alt && id != 0 {
                    match to {
                        Some(to) if to < open.len() => self.order_shelf(part, id, if by > 0 { to + 1 } else { to }, cx),
                        // Past the last one it goes to the part beside.
                        _ => if let Some(p) = part.checked_add_signed(by) {
                            self.move_shelf_to(part, id, p, if by > 0 { 0 } else { usize::MAX }, cx)
                        }
                    }
                } else if !m.alt {
                    // Tabs, the "+" behind them, then the next part.
                    match to {
                        Some(to) if to < open.len() => {
                            self.open_in(part, open[to]);
                            self.shelf.at = Some(SideRow::ShelfTab(open[to]));
                        }
                        Some(to) if to == open.len() => self.shelf.at = Some(SideRow::ShelfTab(0)),
                        _ => if let Some(p) = part.checked_add_signed(by).filter(|p| *p < self.parts()) {
                            self.use_part(p);
                            self.shelf.at = Some(SideRow::ShelfTab(if by > 0 { self.open_shelves(p).first().copied().unwrap_or(0) } else { 0 }));
                            if let (Some(SideRow::ShelfTab(t)), true) = (&self.shelf.at, by > 0) {
                                if *t != 0 {
                                    self.open_in(p, *t);
                                }
                            }
                        }
                    }
                }
            }
            ("up", SideRow::ShelfItem(tab, _)) => self.shelf.at = Some(SideRow::ShelfTab(*tab)),
            ("down" | "enter", SideRow::ShelfTab(tab)) => {
                self.unfold_shelf();
                if let Some(i) = self.shelves.tab(*tab).and_then(|t| t.items.first()) {
                    self.shelf.at = Some(SideRow::ShelfItem(*tab, i.place.path.clone()));
                }
            }
            ("enter", SideRow::ShelfItem(tab, p)) => self.open_shelved(*tab, p.clone(), window, cx),
            (_, SideRow::ShelfItem(_, p)) if cmd.is_some_and(|c| c.id == "rename") && is_bar(p) => {}
            _ if cmd.is_some_and(|c| c.id == "rename") => self.start_naming(at, window, cx),
            ("delete", SideRow::ShelfTab(id)) if !m.modified() && *id != 0 => self.note = Some("シェルフの削除は、右クリックの「削除…」からできます（閉じるだけなら ✕）".into()),
            ("delete", SideRow::ShelfItem(tab, p)) if !m.modified() => {
                let (tab, p) = (*tab, p.clone());
                let i = self.shelves.tab(tab).and_then(|t| t.items.iter().position(|x| x.place.path == p)).unwrap_or(0);
                self.unshelve(tab, &p, cx);
                let near = self.shelves.tab(tab).and_then(|t| t.items.get(i).or(t.items.last())).map(|x| x.place.path.clone());
                self.shelf.at = Some(near.map_or(SideRow::ShelfTab(tab), |p| SideRow::ShelfItem(tab, p)));
            }
            ("menu", _) => self.shelf_context(&at, window, cx),
            ("f10", _) if m.shift => self.shelf_context(&at, window, cx),
            _ => {}
        }
        cx.notify();
        true
    }

    fn shelf_context(&mut self, at: &SideRow, window: &mut Window, cx: &mut Context<Self>) {
        match at {
            SideRow::ShelfTab(id) => {
                let scroll = &self.shelf.tab_scroll[self.part()];
                let b = self.open_shelves(self.part()).iter().position(|t| t == id).and_then(|i| scroll.bounds_for_item(i));
                let at = b.map_or(self.shelf.part_at[self.part()].get().origin + point(s(40.0), s(STRIP)), |b| b.center() + scroll.offset());
                let (on, rels) = if *id == 0 { (On::ShelfPart, vec![]) } else { (On::ShelfTab, vec![id.to_string()]) };
                self.open_context(on, rels, at, window, cx);
            }
            SideRow::ShelfItem(tab, p) => {
                let b = self.shelves.tab(*tab).and_then(|t| t.items.iter().position(|i| i.place.path == *p)).and_then(|i| self.shelf.scroll[self.part()].bounds_for_item(i));
                self.open_context(On::Shelf(*tab), vec![p.clone()], b.map_or(point(px(60.0), px(80.0)), |b| b.center() + self.shelf.scroll[self.part()].offset()), window, cx);
            }
            _ => {}
        }
    }

    // ---- dragging ----

    /// Moves the current shelf along with the mouse: at once within its part, when let go into another one.
    pub(super) fn drag_shelf(&mut self, at: Point<Pixels>, cx: &mut Context<Self>) {
        let own = self.part();
        let far = (at.x - self.shelf.tab_from.x).abs().max((at.y - self.shelf.tab_from.y).abs()) >= px(5.0);
        let Some(id) = self.shelf_tab() else { return };
        if self.grab.is_none() {
            if !far {
                return;
            }
            let name = self.shelves.tab(id).map_or(String::new(), |t| t.name.clone());
            self.grab(tab_key(own, id), Way::Across, self.shelf.tab_from, at, name, None);
        }
        if self.pull(at) {
            cx.notify();
        }
        if self.shelf.moved {
            return;
        }
        let places = |p: usize| -> Option<Vec<(f32, f32)>> {
            (0..self.open_shelves(p).len()).map(|i| self.shelf.tab_scroll[p].bounds_for_item(i)).map(|b| b.map(|b| (f32::from(b.left()), f32::from(b.size.width)))).collect()
        };
        let over = (0..self.parts()).find(|p| *p != own && self.shelf.part_at[*p].get().contains(&at));
        let to = over.and_then(|p| {
            let (v, off) = (places(p)?, f32::from(self.shelf.tab_scroll[p].offset().x));
            let x = f32::from(at.x) - off;
            let i = v.iter().position(|b| x < b.0 + b.1 / 2.0).unwrap_or(v.len());
            let line = v.get(i).map(|b| b.0).or(v.last().map(|b| b.0 + b.1)).unwrap_or(f32::from(self.shelf.tab_scroll[p].bounds().left()));
            Some((p, i, px(line + off)))
        });
        let mine = places(own);
        if let Some(g) = &mut self.grab {
            g.way = if over.is_some() { Way::Free } else { Way::Across };
        }
        if self.shelf.tab_to != to {
            self.shelf.tab_to = to;
            cx.notify();
        }
        if over.is_some() {
            return;
        }
        let (Some(b), Some(i)) = (mine, self.open_shelves(own).iter().position(|t| *t == id)) else { return };
        let to = work::drop_place(&b, i, f32::from(at.x - self.shelf.tab_scroll[own].offset().x));
        if to != i {
            self.shelf.moved = true;
            self.order_shelf(own, id, if to > i { to + 1 } else { to }, cx);
        }
    }

    pub(super) fn drop_shelf_tab(&mut self, cx: &mut Context<Self>) {
        if let (Some((p, i, _)), Some(id)) = (self.shelf.tab_to.take(), self.shelf_tab()) {
            self.move_shelf_to(self.part(), id, p, i, cx);
            if let Some(g) = &mut self.grab {
                g.key = tab_key(p, id);
            }
        }
    }

    pub(super) fn pick_up_shelved(&mut self, tab: u64, path: String, e: &MouseMoveEvent, cx: &mut Context<Self>) {
        let Some(o) = &self.open else { return };
        // Even something lost can be put in order.
        let paths = self.entry(&path).filter(|_| self.can_link(&path) && !(outside(&path) && is_program(&path))).map(|e| o.project.abs(&e.rel)).into_iter().collect();
        self.carry = Some(Carry { paths, at: e.position, outside: false, keys: (e.modifiers.control, e.modifiers.shift), shelf: Some((tab, path)), link: false });
        cx.notify();
    }

    /// Before which item of the shelf in that part something let go at `at` would come, and where to draw a line for it.
    pub(super) fn shelf_gap(&self, p: usize, at: Point<Pixels>) -> (usize, Bounds<Pixels>) {
        let (body, off) = (self.shelf.body[p].get(), self.shelf.scroll[p].offset().x);
        let n = self.shown_shelf(p).and_then(|t| self.shelves.tab(t)).map_or(0, |t| t.items.len());
        let b: Vec<_> = (0..n).map_while(|i| self.shelf.scroll[p].bounds_for_item(i)).collect();
        let i = b.iter().position(|b| at.x < b.center().x + off).unwrap_or(n);
        let x = match (b.get(i), b.last()) {
            (Some(b), _) => b.left() + off - s(3.0),
            (None, Some(b)) => b.right() + off + s(1.0),
            _ => body.left() + s(5.0),
        };
        let x = x.clamp(body.left(), (body.right() - px(2.0)).max(body.left()));
        (i, Bounds::new(point(x, body.top() + s(4.0)), size(px(2.0), s(46.0))))
    }

    /// `to`: the zone of a part, or of one of its tabs.
    pub(super) fn drop_on_shelf(&mut self, to: &str, c: Carry, cx: &mut Context<Self>) {
        let Some(spot) = Spot::of(to) else { return };
        let (p, tab, at) = match spot {
            Spot::Part(p) => (p, self.shown_shelf(p), self.shelf_gap(p, c.at).0),
            Spot::Tab(p, t) => (p, Some(t), usize::MAX),
        };
        self.use_part(p);
        self.slides.turn();
        let Some((from, path)) = c.shelf else {
            let Some(o) = &self.open else { return };
            let v: Vec<_> = c.paths.iter().map(|p| o.project.rel(p)).collect();
            // Onto an empty part: there is nothing it could go to, so it gets a shelf of its own.
            return self.add_to_shelf(&v, Some(tab.unwrap_or(0)), at, cx);
        };
        if let Some(t) = tab {
            self.slides.throw(&item_key(p, t, &path), c.at - point(s(width_of(&path) / 2.0), s(self.item_h() / 2.0)));
        }
        // The same shelf, in this part or another: only the order changes.
        let r = self.shelves.edit(|s| {
            s.tab(from)?.items.iter().find(|i| i.place.path == path)?;
            let to = tab.unwrap_or_else(|| s.add_tab());
            s.move_item(from, &path, to, at).map(|()| to)
        });
        let r = self.kept(r, cx);
        self.shelf.at = r.or(tab.filter(|t| *t == from)).filter(|to| tab.is_none() || self.shown_shelf(p) == Some(*to)).map(|to| SideRow::ShelfItem(to, path.clone()));
        match r {
            Some(to) if tab.is_none() => self.open_in(p, to),
            None if tab.is_some_and(|t| t != from) && self.error.is_none() => self.note = Some("そのシェルフにもうあります".into()),
            _ => {}
        }
    }

    // ---- drawing ----

    pub(super) fn shelf_panel(&mut self, window: &Window, cx: &mut Context<Self>) -> Div {
        self.shelf.moved = false;
        self.tidy_splits();
        let (open, here) = (self.shelf_open(), self.shelf.focus.is_focused(window));
        let all: Vec<ShelfItem> = if open { (0..self.parts()).filter_map(|p| self.shelves.tab(self.shown_shelf(p)?)).flat_map(|t| t.items.clone()).collect() } else { vec![] };
        let more = self.material_files();
        self.look_for_links(all.into_iter().map(|i| i.place.path).chain(more));
        let widths = self.part_widths(window);
        let mut row = div().flex_none().mx(s(MARGIN)).mt(s(MARGIN)).h(s(STRIP + if open { self.body_h() } else { 0.0 })).flex()
            .child(div().absolute().size_0().track_focus(&self.shelf.focus));
        for (p, w) in widths.into_iter().enumerate() {
            if p > 0 {
                row = row.child(self.part_edge(p - 1, here, cx));
            }
            row = row.child(self.shelf_part(p, w, window, cx));
        }
        row
    }

    fn shelf_part(&mut self, p: usize, width: f32, window: &Window, cx: &mut Context<Self>) -> Stateful<Div> {
        let t = th();
        let (open, now, own) = (self.shelf_open(), self.shown_shelf(p), p == self.part());
        let here = own && self.shelf.focus.is_focused(window);
        let ring = |r: &SideRow| if here && self.shelf.at.as_ref() == Some(r) { rgb(t.focus) } else { rgba(0) };
        let head = (p == 0).then(|| div().id("shelf-head").flex_none().h(s(24.0)).pl(s(2.0)).pr(s(10.0)).flex().items_center().gap(s(4.0)).cursor_pointer().text_size(s(t.size_small)).font_weight(FontWeight::BOLD).text_color(rgb(t.heading))
            .tooltip(tip(if open { "シェルフをたたむ" } else if self.layout.shelf_open { "シェルフを開く（高さが足りないので、たたんでいます）" } else { "シェルフを開く" })).hover(|x| x.text_color(rgb(t.strong)))
            .child(icon(if open { "down" } else { "right" }, 9.0, t.dim)).children((width >= 260.0).then_some("シェルフ"))
            .on_click(cx.listener(|m, _, _, cx| {
                m.turn_shelf_panel();
                cx.notify();
            })));
        let front: slides::Target = Rc::default();
        let held = now.is_some_and(|n| self.grabbed(&tab_key(p, n)));
        let tabs: Vec<_> = self.open_shelves(p).into_iter().filter_map(|i| self.shelves.tab(i)).map(|tab| {
            let (id, on, row) = (tab.id, now == Some(tab.id), SideRow::ShelfTab(tab.id));
            let d = div().id(("shelf-tab", id as usize)).when(self.grabbed(&tab_key(p, id)), |d| d.opacity(0.0)).relative().flex_none().h(s(24.0)).max_w(s(180.0)).flex().items_center().pl(s(11.0)).pr(s(if on { 0.0 } else { 11.0 })).rounded_t(s(3.0)).border_1().border_color(ring(&row)).text_size(s(t.size_small)).text_color(rgb(if on { t.strong } else { t.dim }))
                .when(!on, |d| d.group(LIT).hover(|x| x.bg(rgb(t.side)).text_color(rgb(t.dim_on))));
            if own && self.naming.as_ref() == Some(&row) {
                return (id, d.px(s(2.0)).child(self.name_box().h(s(20.0)).w(s(110.0))));
            }
            let close = on.then(|| div().id("shelf-close").flex_none().w(s(24.0)).h_full().flex().items_center().justify_center().quiet(t.dim).hover(|x| x.text_color(rgb(t.strong)).bg(rgb(t.hover))).rounded_tr(s(3.0)).child(icon("close", 10.0, t.dim))
                .tooltip(tip("閉じる（シェルフは保存されています。＋ からまた開けます）"))
                .on_mouse_down(MouseButton::Left, cx.listener(move |m, _, _, cx| {
                    cx.stop_propagation();
                    m.close_shelf(p, id, cx)
                })));
            (id, d.children(self.zone(&Spot::Tab(p, id).zone(), cx)).child(text(tab.name.clone()).min_w_0()).children(close)
                .tooltip(tip(format!("{}（{} 件）{}{}", tab.name, tab.items.iter().filter(|i| !i.is_bar()).count(), self.also_open(p, id), self.rename_hint("名前を変更"))))
                .on_mouse_down(MouseButton::Left, cx.listener(move |m, e: &MouseDownEvent, w, cx| {
                    cx.stop_propagation();
                    if e.click_count == 2 {
                        return m.start_naming(SideRow::ShelfTab(id), w, cx);
                    }
                    w.focus(&m.shelf.focus, cx);
                    m.shelf.at = Some(SideRow::ShelfTab(id));
                    m.drag = Some(Drag::Shelf);
                    m.shelf.tab_from = e.position;
                    m.open_in(p, id);
                    cx.notify();
                }))
                .on_mouse_down(MouseButton::Middle, cx.listener(move |m, _, _, cx| {
                    cx.stop_propagation();
                    m.close_shelf(p, id, cx)
                }))
                .on_mouse_down(MouseButton::Right, cx.listener(move |m, e: &MouseDownEvent, w, cx| {
                    cx.stop_propagation();
                    m.open_in(p, id);
                    m.open_context(On::ShelfTab, vec![id.to_string()], e.position, w, cx)
                })))
        }).map(|(id, d)| {
            let (d, front) = (self.slides.wrap(tab_key(p, id), Point::default(), d), front.clone());
            if now == Some(id) { d.see(move |b| front.set(Some(b))) } else { d }
        }).collect();
        let small = |id: (&'static str, usize), pic: &'static str, help: &'static str, on: On, cx: &mut Context<Self>| {
            icon_button(id, pic, help, false).on_click(cx.listener(move |m, e: &ClickEvent, w, cx| {
                m.use_part(p);
                m.open_context(on, vec![], e.position(), w, cx)
            }))
        };
        let strip = div().h(s(STRIP)).flex_none().pt(s(3.0)).pl(s(8.0)).pr(s(3.0)).flex().items_center().gap(s(2.0)).bg(rgb(t.shelf_tabs)).rounded_t(s(t.r_panel)).when(!open, |d| d.rounded_b(s(t.r_panel)))
            .child(self.slides.under(front_key(p), front, Some(self.shelf.tab_scroll[p].clone()), (!held).then_some(t.shelf), s(3.0)))
            .children(head)
            .child(div().id(("shelf-tabs", p)).min_w_0().flex().gap(s(2.0)).overflow_x_scroll().track_scroll(&self.shelf.tab_scroll[p]).children(tabs))
            .child(small(("shelf-saved", p), "plus", "保存したシェルフを開く・新しく作る", On::Saved, cx).border_1().border_color(ring(&SideRow::ShelfTab(0))))
            .child(div().flex_1())
            .child(small(("shelf-part", p), "down", "分割・移動", On::ShelfPart, cx));
        let at = self.shelf.part_at[p].clone();
        let line = self.shelf.tab_to.filter(|x| x.0 == p).map(|x| div().absolute().top(s(3.0)).left((x.2 - self.shelf.part_at[p].get().left()).max(px(0.0))).w(px(2.0)).h(s(24.0)).bg(rgb(t.accent)));
        div().id(("shelf-part-box", p)).relative().flex_none().w(s(width)).h_full().flex().flex_col()
            .capture_any_mouse_down(cx.listener(move |m, _, _, _| m.use_part(p)))
            .child(canvas(move |b, _, _| at.set(b), |_, _, _, _| {}).absolute().size_full())
            .child(strip).children(open.then(|| self.shelf_body(p, now, window, cx))).children(line)
    }

    fn shelf_body(&mut self, p: usize, now: Option<u64>, window: &Window, cx: &mut Context<Self>) -> Div {
        let t = th();
        let own = p == self.part();
        let items = now.and_then(|n| self.shelves.tab(n)).map_or(vec![], |t| t.items.clone());
        let (here, tab, empty) = (own && self.shelf.focus.is_focused(window), now.unwrap_or(0), items.is_empty());
        let scale = window.scale_factor();
        // The things make room for one of the shelf that is dragged over them.
        let held = self.carry.as_ref().and_then(|c| c.shelf.clone().map(|x| (x, c.at)));
        let over = held.as_ref().filter(|h| now.is_some() && self.shelf.body[p].get().contains(&h.1)).map(|h| (self.shelf_gap(p, h.1).0, items.iter().position(|i| h.0.0 == tab && i.place.path == h.0.1), width_of(&h.0.1) + 4.0));
        let aside = move |i: usize| point(over.map_or(px(0.0), |(to, own, w)| s(w * own.map_or(if i >= to { 1.0 } else { 0.0 }, |own| slides::aside(i, own, to)))), px(0.0));
        let held = held.map(|h| h.0);
        let slides = self.slides.clone();
        let keys: Vec<_> = items.iter().map(|i| (item_key(p, tab, &i.place.path), held.as_ref().is_some_and(|h| h.0 == tab && h.1 == i.place.path))).collect();
        let items: Vec<_> = items.into_iter().enumerate().map(|(i, it)| {
            let path = it.place.path.clone();
            let row = SideRow::ShelfItem(tab, path.clone());
            let on = own && self.shelf.at.as_ref() == Some(&row);
            if is_bar(&path) {
                let line = path.starts_with(BAR);
                let light = rgba(0xffffff14);
                let edge = if on && here { rgb(t.focus) } else if on { rgb(t.accent) } else { rgba(0) };
                let (p1, p2) = (path.clone(), path.clone());
                return div().id(("shelved", i)).relative().flex_none().w(s(width_of(&path))).h(s(self.item_h())).flex().items_center().justify_center().rounded(s(t.r_button)).border_1().border_color(edge)
                    .when(on, |d| d.bg(light)).when(!line && !on, |d| d.hover(|x| x.bg(light)))
                    .when(line, |d| d.child(div().w(px(t.bar_w)).h(s(self.item_h() - 12.0)).bg(rgb(t.bar))))
                    .tooltip(tip(format!("{}　ドラッグか Alt+←→ で移動、Delete で削除、右クリックでメニュー", it.label())))
                    .on_mouse_down(MouseButton::Left, cx.listener(move |m, e: &MouseDownEvent, w, cx| {
                        cx.stop_propagation();
                        w.focus(&m.shelf.focus, cx);
                        m.shelf.at = Some(SideRow::ShelfItem(tab, p1.clone()));
                        m.shelf.press = Some((e.position, tab, p1.clone()));
                        cx.notify();
                    }))
                    .on_mouse_down(MouseButton::Right, cx.listener(move |m, e: &MouseDownEvent, w, cx| {
                        cx.stop_propagation();
                        m.shelf.at = Some(SideRow::ShelfItem(tab, p2.clone()));
                        m.open_context(On::Shelf(tab), vec![p2.clone()], e.position, w, cx)
                    }));
            }
            let e = self.entry(&path).cloned();
            let (root, away) = (path == ROOT, outside(&path));
            let trouble = self.trouble(&path);
            let lost = if away { trouble.is_some() } else { self.loaded && e.is_none() && !root };
            let label = self.shelf_label(&it);
            let program = is_program(&path) && !lost && (away || e.as_ref().is_some_and(|e| e.kind != Kind::Dir && !e.online));
            let key = e.as_ref().map(|e| e.key);
            let at = self.open.as_ref().map(|o| o.project.abs(real(&path)));
            let pic = match &e {
                _ if root => self.folder_sign("", 22.0),
                // Windows has the icon once it is known that the program is there.
                _ if program && key.is_some() => div().size(s(24.0)).flex_none().child(self.file_icon(&at.unwrap_or_default(), key.unwrap_or(0), true, f32::from(s(24.0)), scale)).into_any_element(),
                _ if away && is_program(&path) => icon("file", 22.0, t.dim).into_any_element(),
                Some(e) if e.kind == Kind::Dir && lost => icon("folder-line", 22.0, t.dim).into_any_element(),
                Some(e) if e.kind == Kind::Dir => self.folder_sign(&path, 22.0),
                Some(e) => {
                    let e = e.clone();
                    div().size(s(22.0)).flex_none().rounded(px(2.0)).overflow_hidden().bg(rgb(t.thumb)).child(self.picture(&e, f32::from(s(22.0)), scale)).into_any_element()
                }
                None => icon(if it.place.is_file() { "file" } else { "folder" }, 22.0, t.dim).into_any_element(),
            };
            let edge = if on && here { t.focus } else if lost && trouble != Some(Trouble::Loose) { t.lost_edge } else if on { t.accent } else { t.item_edge };
            let d = div().id(("shelved", i)).relative().flex_none().w(s(width_of(&path))).h(s(self.item_h())).flex().flex_col().items_center().justify_center().gap(s(3.0)).px(s(2.0)).rounded(s(t.r_button)).border_1().border_color(rgb(edge))
                .bg(rgb(if on { t.selected } else { t.raised })).text_size(s(t.size_tiny)).line_height(s(14.0)).text_color(rgb(if lost && on { t.faint_on } else if lost { t.faint } else { t.text })).child(pic);
            if own && self.naming.as_ref() == Some(&row) {
                return d.child(self.name_box().flex_none().w(s(60.0)).h(s(16.0)).px(px(1.0)));
            }
            let full = self.open.as_ref().map_or(String::new(), |o| o.project.display_path(real(&path), self.prefs.full_paths || root));
            let zone = e.filter(|e| e.kind == Kind::Dir && !lost && self.carry.as_ref().is_some_and(|c| c.shelf.is_none())).and_then(|_| self.zone(&path, cx));
            let (p1, p2, p3) = (path.clone(), path.clone(), real(&path).to_string());
            d.on_mouse_down(MouseButton::Middle, self.middle(Middle::Folder(p3), cx)).child(text(label).max_w(s(62.0)))
                // Beside the middle it is put next to the folder, not into it.
                .children(zone.map(|z| div().absolute().top_0().bottom_0().left(s(15.0)).right(s(15.0)).child(z)))
                .when(lost && trouble != Some(Trouble::Loose), |d| d.child(div().absolute().top_0().right(s(3.0)).text_color(rgb(if trouble == Some(Trouble::Away) { t.faint } else { t.warn })).text_size(s(t.size_small)).child("⚠")))
                .when(!on, |d| d.group(LIT).hover(|x| x.bg(rgb(t.hover))))
                .tooltip(tip(if lost { format!("{}: {full}", trouble.map_or("見つかりません", Trouble::text)) } else { format!("{full}　{}{}", if program { "ダブルクリックで起動" } else { "ダブルクリックで開く" }, self.rename_hint("表示名を変更")) }))
                .on_mouse_down(MouseButton::Left, cx.listener(move |m, e: &MouseDownEvent, w, cx| {
                    cx.stop_propagation();
                    if e.click_count == 2 {
                        return m.open_shelved(tab, p1.clone(), w, cx);
                    }
                    w.focus(&m.shelf.focus, cx);
                    m.shelf.at = Some(SideRow::ShelfItem(tab, p1.clone()));
                    m.shelf.press = Some((e.position, tab, p1.clone()));
                    cx.notify();
                }))
                .on_mouse_down(MouseButton::Right, cx.listener(move |m, e: &MouseDownEvent, w, cx| {
                    cx.stop_propagation();
                    m.shelf.at = Some(SideRow::ShelfItem(tab, p2.clone()));
                    m.open_context(On::Shelf(tab), vec![p2.clone()], e.position, w, cx)
                }))
        }).zip(keys).enumerate().map(|(i, (d, (key, held)))| slides.wrap(key, aside(i), d.when(held, |d| d.opacity(if over.is_some() { 0.0 } else { 0.35 })))).collect();
        let add = div().id(("shelf-add", p)).flex_none().h(s(self.item_h())).px(s(12.0)).flex().items_center().rounded(s(t.r_button)).border_1().border_dashed().border_color(rgb(t.popup_edge)).text_size(s(t.size_small)).quiet(t.dim).cursor_pointer()
            .group(LIT).hover(|x| x.bg(rgb(t.raised)).text_color(rgb(t.dim_on)))
            .child(div().child("＋ 追加…").when(empty, |d| d.child("よく使うフォルダやアセットを、ここへドラッグして置けます（右クリックの「シェルフに追加」でも）")))
            .on_click(cx.listener(|m, e: &ClickEvent, w, cx| m.open_context(On::ShelfAdd, vec![], e.position(), w, cx)));
        let at = self.shelf.body[p].clone();
        let zone = self.zone(&Spot::Part(p).zone(), cx);
        let body = div().relative().h(s(self.body_h())).flex_none().bg(rgb(t.shelf)).rounded_b(s(t.r_panel))
            .child(canvas(move |b, _, _| at.set(b), |_, _, _, _| {}).absolute().size_full())
            .children(zone);
        if now.is_none() && !self.shelves.tabs.is_empty() {
            return body.flex().items_center().px(s(12.0)).text_size(s(t.size_small)).quiet(t.dim).child(div().min_w_0().line_clamp(2).child("上の ＋ から、保存したシェルフを開けます。"))
                .on_mouse_down(MouseButton::Right, cx.listener(|m, e: &MouseDownEvent, w, cx| m.open_context(On::Saved, vec![], e.position, w, cx)));
        }
        let scroll = self.shelf.scroll[p].clone();
        let was = hidden_sides(&scroll);
        // Known only once it is laid out: then it is drawn again, with or without the buttons.
        let see = canvas(|_, _, _| {}, move |_, _, w, _| {
            if hidden_sides(&scroll) != was {
                w.on_next_frame(|w, _| w.refresh());
            }
        }).absolute().size_0();
        // They lie over the things, which so have the same place with and without them.
        let push = |by: f32, cx: &mut Context<Self>| {
            let (id, sign, angle) = if by < 0.0 { ("shelf-back", "‹", 90.0) } else { ("shelf-on", "›", 270.0) };
            div().id((id, p)).debug_selector(|| id.into()).absolute().top_0().bottom_0().map(|d| if by < 0.0 { d.left_0().rounded_bl(s(t.r_panel)) } else { d.right_0().rounded_br(s(t.r_panel)) }).w(s(30.0)).flex().items_center()
                .bg(linear_gradient(angle, linear_color_stop(rgb(t.shelf), 0.65), linear_color_stop(rgba(t.shelf << 8), 1.0))).when(by > 0.0, |d| d.justify_end())
                .occlude().cursor_pointer().text_color(rgb(t.item)).child(div().w(s(18.0)).h(s(self.item_h())).flex().items_center().justify_center().rounded(s(t.r_button)).group(LIT).hover(|x| x.bg(rgb(t.hover))).child(sign))
                .on_mouse_down(MouseButton::Left, cx.listener(move |m, _, _, cx| {
                    cx.stop_propagation();
                    m.pushed_shelf(p, by > 0.0, cx);
                    let h = &m.shelf.scroll[p];
                    let step = (h.bounds().size.width - s(70.0)).max(s(70.0));
                    h.set_offset(point((h.offset().x - step * by).clamp(-h.max_offset().x, px(0.0)), h.offset().y));
                    cx.notify();
                }))
        };
        // Whoever clicks on until the end has one click too many: it must not reach what the button was lying on.
        let spare = |on: bool, cx: &mut Context<Self>| {
            div().id(("shelf-spare", p)).absolute().top_0().bottom_0().map(|d| if on { d.right_0() } else { d.left_0() }).w(s(30.0)).occlude()
                .on_mouse_down(MouseButton::Left, cx.listener(move |m, _, _, cx| {
                    cx.stop_propagation();
                    m.pushed_shelf(p, on, cx);
                }))
        };
        let late = |on: bool| self.shelf.pushed.is_some_and(|x| (x.0, x.1) == (p, on) && x.2.elapsed() < LATE);
        let back = if was.0 { Some(push(-1.0, cx)) } else { late(false).then(|| spare(false, cx)) };
        let on = if was.1 { Some(push(1.0, cx)) } else { late(true).then(|| spare(true, cx)) };
        let items = div().id(("shelf-items", p)).flex_1().min_w_0().h_full().px(s(8.0)).flex().items_center().gap(s(4.0)).overflow_x_scroll().track_scroll(&self.shelf.scroll[p]).children(items).child(add);
        self.shelf.came[p].take_if(|c| c.0.elapsed() > slides::TIME);
        let items = match self.shelf.came[p].filter(|_| self.slides.on()) {
            Some((when, side)) => items.with_animation(ElementId::Name(format!("shelf-came {p} {when:?}").into()), Animation::new(slides::TIME), move |d, k| {
                let left = slides::left(slides::TIME.mul_f32(k));
                d.relative().left(s(28.0 * side * left)).opacity(1.0 - left)
            }).into_any_element(),
            None => items.into_any_element(),
        };
        body.child(div().size_full().flex().items_center().overflow_hidden().child(items))
            .children(back).children(on)
            .child(see)
            .on_mouse_down(MouseButton::Right, cx.listener(|m, e: &MouseDownEvent, w, cx| m.open_context(On::ShelfAdd, vec![], e.position, w, cx)))
    }

    fn pushed_shelf(&mut self, part: usize, on: bool, cx: &mut Context<Self>) {
        self.shelf.pushed = Some((part, on, std::time::Instant::now()));
        cx.spawn(async move |this, cx| {
            cx.background_executor().timer(LATE).await;
            let _ = this.update(cx, |_, cx| cx.notify());
        })
        .detach();
    }

    /// Pictures of files on the shelf.
    pub(super) fn shelf_files(&self) -> impl Iterator<Item = &Entry> {
        let parts = if self.shelf_open() { 0..self.parts() } else { 0..0 };
        parts.filter_map(|p| self.shelves.tab(self.shown_shelf(p)?)).flat_map(|t| &t.items).filter_map(|i| self.entry(&i.place.path))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use core::prelude::v1::test;

    #[test]
    fn folds_without_flicker() {
        // Rows of 26: three need 78. The window grows and shrinks by single steps around the limit.
        let one = |now: bool, room: f32| folds(now, [(room, 1.0)].into_iter(), 70.0, 26.0);
        assert_eq!([one(false, 148.0), one(false, 147.0), one(true, 148.0), one(true, 161.0), one(true, 162.0)], [false, true, true, true, false]);
        // The lower of two panes one above the other counts, too; each gives only its share.
        assert!(folds(false, [(200.0, 0.7), (90.0, 0.3)].into_iter(), 70.0, 26.0));
        assert!(!folds(false, [(200.0, 0.7), (100.0, 0.3)].into_iter(), 70.0, 26.0));
        assert!(!folds(false, [].into_iter(), 70.0, 26.0));
    }
}
