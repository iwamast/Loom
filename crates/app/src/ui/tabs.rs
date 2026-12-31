//! Browser tabs, splitting into two panes, and going back and forth between folders.
use super::frame::{text, Drag, tip};
use super::slides::Way;
use super::*;

pub(super) const TABS_H: f32 = 34.0;

/// What tells folders of the same name apart: the name of the folder above, and of the one above that if need be.
/// Empty for a name that is there only once, however many tabs show that folder.
fn parents(dirs: &[&str], root: &str) -> Vec<String> {
    let up = |d: &str, n: usize| -> Vec<String> {
        let mut v: Vec<_> = std::iter::once(root).filter(|_| !outside(d)).chain(d.split('/').filter(|x| !x.is_empty())).map(str::to_string).collect();
        v.pop();
        v.split_off(v.len().saturating_sub(n))
    };
    let name = |d: &str| d.rsplit('/').next().unwrap_or("").to_lowercase();
    dirs.iter().map(|d| {
        let same: Vec<_> = dirs.iter().filter(|o| o != &d && name(o) == name(d)).collect();
        if d.is_empty() || same.is_empty() {
            return String::new();
        }
        let n = if same.iter().any(|o| up(o, 1) == up(d, 1)) { 2 } else { 1 };
        up(d, n).iter().map(|x| format!("{x}/")).collect()
    }).collect()
}

/// What a click with the middle button is about.
#[derive(Clone)]
pub(super) enum Middle {
    /// Opens it in a tab of its own.
    Folder(String),
    /// Closes it.
    Tab(usize),
}

/// What lies behind the tab in front.
pub(super) const FRONT: &str = "tab-front";
/// The tabs that show no folder.
pub(super) const SETUP: &str = "own setup";
pub(super) const UE: &str = "own ue";

/// A closed tab, which shrinks at its old place.
pub(super) struct Gone {
    id: usize,
    since: std::time::Instant,
    at: Bounds<Pixels>,
    label: String,
    front: bool,
}

pub(super) fn tab_key(id: usize) -> String {
    format!("tab {id}")
}

/// A tab that is pressed.
pub(super) struct Held {
    id: usize,
    /// Where it was pressed, and then where the mouse is.
    from: Point<Pixels>,
    moved: bool,
    /// Its place among the tabs before.
    place: usize,
    /// Not the tab, but this pane of it.
    pane: bool,
    /// It is over the pane, and would become a second one on this side.
    side: Option<Side>,
}

#[derive(Clone, Copy, PartialEq, Debug)]
enum Side {
    Left,
    Right,
    Above,
    Below,
}

impl Side {
    /// Each half of the pane stands for its side. Above and below are a quarter of the height each, and only in the
    /// middle, so that the way to the left and right edge is never through them.
    fn of(b: Bounds<Pixels>, at: Point<Pixels>) -> Option<Self> {
        if !b.contains(&at) {
            return None;
        }
        let (x, y) = ((at.x - b.left()) / b.size.width, (at.y - b.top()) / b.size.height);
        Some(match (x, y) {
            (x, y) if (0.3..0.7).contains(&x) && y < 0.25 => Side::Above,
            (x, y) if (0.3..0.7).contains(&x) && y > 0.75 => Side::Below,
            (x, _) if x < 0.5 => Side::Left,
            _ => Side::Right,
        })
    }

    /// Whether the panes are one above the other, and the new one is the first.
    fn ways(self) -> (bool, bool) {
        (matches!(self, Side::Above | Side::Below), matches!(self, Side::Left | Side::Above))
    }

    fn half(self, b: Bounds<Pixels>) -> Bounds<Pixels> {
        let (vertical, first) = self.ways();
        let part = if vertical { size(b.size.width, b.size.height / 2.0) } else { size(b.size.width / 2.0, b.size.height) };
        let at = if first { b.origin } else { b.bottom_right() - point(part.width, part.height) };
        Bounds::new(at, part)
    }
}

impl Main {
    /// For everything that stands for a folder.
    pub(super) fn middle(&self, what: Middle, cx: &mut Context<Self>) -> impl Fn(&MouseDownEvent, &mut Window, &mut App) + 'static {
        cx.listener(move |m, e: &MouseDownEvent, _, _| m.middle = Some((e.position, what.clone())))
    }

    /// Only a click counts, so that nothing happens when the mouse was moved in between.
    pub(super) fn middle_up(&mut self, at: Point<Pixels>, cx: &mut Context<Self>) {
        let Some((from, what)) = self.middle.take() else { return };
        if (at.x - from.x).abs().max((at.y - from.y).abs()) >= px(5.0) {
            return;
        }
        match what {
            Middle::Folder(f) => self.open_behind(f, cx),
            Middle::Tab(id) => self.close_one(id, cx),
        }
    }

    /// A folder in a new tab right of the current one, which stays in front.
    fn open_behind(&mut self, folder: String, cx: &mut Context<Self>) {
        if !self.loaded || places::coll_of(&folder).is_some() || !self.is_dir(&folder) {
            return;
        }
        let at = self.tabs.at;
        self.tabs.add();
        self.tabs.cur_mut().go(folder.clone());
        self.recall();
        self.tabs.at = at;
        self.slides.turn();
        self.note = Some(format!("新しいタブで開きました: {}", self.place_name(&folder)));
        cx.notify();
    }

    fn is_dir(&self, rel: &str) -> bool {
        places::there(rel, &self.entries, &self.colls, &self.external)
    }

    pub(super) fn can_travel(&self, pane: usize, back: bool) -> bool {
        self.tabs.pane(pane).can_travel(back, |r| self.is_dir(r))
    }

    pub(super) fn travel(&mut self, back: bool, cx: &mut Context<Self>) {
        if self.quick.is_open() || !self.loaded {
            return;
        }
        let (all, colls, ext) = (&self.entries, &self.colls, &self.external);
        if self.tabs.cur_mut().travel(back, |r| places::there(r, all, colls, ext)) {
            self.typed = Some(std::time::Instant::now());
            self.arrived(cx);
        }
    }

    /// After the current pane got another folder.
    pub(super) fn arrived(&mut self, cx: &mut Context<Self>) {
        self.leave_setup();
        self.note_opened(&self.tabs.cur().p.folder.clone());
        self.recall();
        self.reveal();
        self.list_pane(self.tabs.tab().at);
        self.build_tree();
        cx.notify();
    }

    /// Unfolds the tree down to the current folder, unless the user wants it to stay as it is.
    pub(super) fn reveal(&mut self) {
        if self.set.tree_still {
            return;
        }
        let mut up = self.tabs.cur().p.folder.as_str();
        while let Some((d, _)) = up.rsplit_once('/') {
            if outside(d) && self.external.root_of(d).is_none() {
                break;
            }
            if !self.expanded.contains(d) {
                self.expanded.insert(d.to_string());
            }
            up = d;
        }
    }

    /// The search box belongs to the current pane.
    pub(super) fn sync_search(&mut self, cx: &mut Context<Self>) {
        let t = self.tabs.cur().query.text.clone();
        if self.search.read(cx).text() != t {
            self.search.update(cx, |s, cx| s.set_text(&t, cx));
        }
    }

    pub(super) fn activate(&mut self, pane: usize, cx: &mut Context<Self>) {
        let t = self.tabs.tab_mut();
        if t.at != pane && pane < t.panes.len() {
            t.at = pane;
            (self.menu, self.menu_before) = (Menu::None, Menu::None);
            self.sync_search(cx);
            self.reveal();
            self.build_tree();
            cx.notify();
        }
    }

    /// After another tab came to the front, or panes were added or closed.
    fn switched(&mut self, start: std::time::Instant, cx: &mut Context<Self>) {
        self.menu = Menu::None;
        self.typed = Some(start);
        self.ready_logged = false;
        self.tabs.rest();
        self.sync_search(cx);
        self.reveal();
        self.relist();
        self.slides.turn();
        self.tab_scroll.scroll_to_item(self.tabs.at + 1);
        cx.notify();
    }

    pub(super) fn change_tabs(&mut self, f: impl FnOnce(&mut Self), cx: &mut Context<Self>) {
        let t = std::time::Instant::now();
        self.close_quick(cx);
        self.leave_setup();
        f(self);
        self.switched(t, cx);
    }

    /// A folder in a tab of its own, beside the current one.
    pub(super) fn open_tab(&mut self, folder: String, cx: &mut Context<Self>) {
        self.note_opened(&folder);
        self.change_tabs(|m| {
            m.tabs.add();
            m.tabs.cur_mut().go(folder);
            m.recall();
        }, cx);
    }

    pub(super) fn close_tab(&mut self, cx: &mut Context<Self>) {
        if self.setup_front() {
            return self.close_setup(cx);
        }
        if self.ue_front() {
            return self.close_materials(cx);
        }
        self.close_one(self.tabs.tab().id, cx);
    }

    /// A tab is about to be closed: it shrinks away while the others take its place.
    pub(super) fn leaves(&mut self, key: &str, id: usize, label: String, front: bool) {
        let at = self.slides.place(key).filter(|_| self.slides.on());
        self.tab_gone = at.map(|at| Gone { id, since: std::time::Instant::now(), at, label, front });
        self.slides.turn();
    }

    pub(super) fn close_one(&mut self, id: usize, cx: &mut Context<Self>) {
        if self.tabs.list.iter().any(|t| t.id == id && t.pinned) {
            self.note = Some("固定したタブは閉じません（右クリックの「固定を外す」で外せます）".into());
            return cx.notify();
        }
        let (front, ue) = (self.setup_front(), self.ue_front());
        let label = self.tab_face(id).0;
        self.leaves(&tab_key(id), id, label, self.tabs.tab().id == id && !self.files_hidden());
        self.change_tabs(|m| {
            let last = m.tabs.list.len() == 1;
            m.tabs.close(id);
            if last {
                m.recall();
            }
        }, cx);
        if let Some(x) = &mut self.setup {
            x.front = front;
        }
        self.ue.front = ue;
    }

    pub(super) fn turn_pin(&mut self, id: usize, cx: &mut Context<Self>) {
        self.tabs.turn_pin(id);
        self.slides.turn();
        cx.notify();
    }

    pub(super) fn new_tab(&mut self, cx: &mut Context<Self>) {
        self.change_tabs(|m| m.tabs.add(), cx);
    }

    pub(super) fn split(&mut self, vertical: bool, cx: &mut Context<Self>) {
        self.change_tabs(|m| m.tabs.tab_mut().split(vertical), cx);
    }

    pub(super) fn close_pane(&mut self, cx: &mut Context<Self>) {
        self.change_tabs(|m| m.tabs.tab_mut().close_pane(), cx);
    }

    pub(super) fn tab_face(&self, id: usize) -> (String, Option<String>) {
        self.tabs.list.iter().find(|t| t.id == id).map_or(Default::default(), |t| {
            let names: Vec<_> = t.panes.iter().map(|v| self.place_name(&v.p.folder)).collect();
            (names.join("　|　"), Some(t.panes[0].p.folder.clone()))
        })
    }

    fn pane_face(&self, v: &work::View) -> (String, Option<String>) {
        (self.place_name(&v.p.folder), Some(v.p.folder.clone()))
    }

    fn hold_tab(&mut self, id: usize, from: Point<Pixels>) {
        let Some(place) = self.tabs.list.iter().position(|t| t.id == id) else { return };
        self.drag = Some(Drag::Tab);
        self.tab_held = Some(Held { id, from, moved: false, place, pane: false, side: None });
    }

    /// By the empty part of its path: over the tabs it can be let go to become one of them.
    pub(super) fn hold_pane(&mut self, from: Point<Pixels>) {
        // What is a folder there is dragged as such.
        if self.tabs.tab().panes.len() > 1 && self.link_press.is_none() {
            self.drag = Some(Drag::Tab);
            self.tab_held = Some(Held { id: self.tabs.tab().id, from, moved: false, place: 0, pane: true, side: None });
        }
    }

    pub(super) fn apart(&mut self, id: usize, cx: &mut Context<Self>) {
        if !self.files_hidden() && self.tabs.list.iter().any(|t| t.id == id && t.panes.len() > 1) {
            self.change_tabs(|m| _ = m.tabs.apart(id), cx);
        }
    }

    /// The whole row of the tabs, also where there are none.
    fn strip_at(&self) -> Bounds<Pixels> {
        let (b, p) = (self.tab_scroll.bounds(), self.panes_at.get());
        Bounds::from_corners(point(p.left(), b.top() - s(4.0)), point(p.right(), b.bottom()))
    }

    /// The first thing in the row is what lies behind the tabs.
    pub(super) fn tab_bounds(&self, i: usize) -> Option<Bounds<Pixels>> {
        self.tab_scroll.bounds_for_item(i + 1)
    }

    /// Moves the held tab along with the mouse. Over the panes it can be let go to become one of them.
    pub(super) fn drag_tab(&mut self, at: Point<Pixels>, cx: &mut Context<Self>) {
        let front = self.files_hidden();
        let Some(h) = &mut self.tab_held else { return };
        if !h.moved && (at.x - h.from.x).abs().max((at.y - h.from.y).abs()) < px(5.0) {
            return;
        }
        let (id, first, press) = (h.id, !h.moved, h.from);
        (h.moved, h.from) = (true, at);
        if h.pane {
            return cx.notify();
        }
        let panes = self.panes_at.get();
        h.side = Side::of(panes, at).filter(|_| !front && self.tabs.can_join(id));
        cx.notify();
        let in_strip = at.y <= self.tab_scroll.bounds().bottom() + s(8.0);
        if !in_strip {
            // The small label takes its place.
            self.release();
        } else if first || self.grab.is_none() {
            let (label, pic) = self.tab_face(id);
            self.grab(tab_key(id), Way::Across, if first { press } else { at }, at, label, pic);
        }
        self.pull(at);
        // Places are known only after the moved tab has been drawn.
        if self.tab_moved || !in_strip {
            return;
        }
        let bounds: Option<Vec<_>> = (0..self.tabs.list.len()).map(|i| self.tab_bounds(i)).map(|b| b.map(|b| (f32::from(b.left()), f32::from(b.size.width)))).collect();
        let (Some(bounds), Some(i)) = (bounds, self.tabs.list.iter().position(|t| t.id == id)) else { return };
        let to = work::drop_place(&bounds, i, f32::from(at.x - self.tab_scroll.offset().x));
        if to != i && self.tabs.order(i, to) {
            self.slides.turn();
            self.tab_moved = true;
            self.tab_scroll.scroll_to_item(to + 1);
        }
    }

    pub(super) fn drop_tab(&mut self, cx: &mut Context<Self>) {
        let Some(h) = self.tab_held.take() else { return };
        cx.notify();
        if h.pane {
            if h.moved && self.strip_at().contains(&h.from) {
                self.apart(h.id, cx);
            }
            return;
        }
        if let Some(side) = h.side {
            let (vertical, first) = side.ways();
            return self.change_tabs(|m| _ = m.tabs.join(h.id, vertical, first), cx);
        }
        // Only a click brings it to the front: the one in front may be what it is dragged to.
        if let Some(i) = self.tabs.list.iter().position(|t| t.id == h.id).filter(|i| !h.moved && (*i != self.tabs.at || self.files_hidden())) {
            self.change_tabs(|m| m.tabs.at = i, cx);
        }
    }

    /// Back to where it was.
    pub(super) fn give_up_tab(&mut self) {
        let Some(h) = self.tab_held.take().filter(|h| !h.pane) else { return };
        if let Some(i) = self.tabs.list.iter().position(|t| t.id == h.id) {
            self.tabs.order(i, h.place.min(self.tabs.list.len() - 1));
            self.slides.turn();
        }
    }

    /// What the dragged tab would become, and its name at the mouse.
    pub(super) fn tab_signs(&self) -> Vec<AnyElement> {
        let Some(h) = self.tab_held.as_ref().filter(|h| h.moved) else { return vec![] };
        let (t, b) = (th(), self.panes_at.get());
        let into = Some(self.strip_at()).filter(|b| h.pane && b.contains(&h.from));
        let area = h.side.map(|x| x.half(b)).or(into).map(|b| {
            div().absolute().left(b.left()).top(b.top()).w(b.size.width).h(b.size.height).rounded(s(t.r_pane)).border_2().border_color(rgb(t.accent)).bg(rgba(t.accent << 8 | 0x47)).into_any_element()
        });
        let below = h.pane || h.from.y > self.tab_scroll.bounds().bottom() + s(8.0);
        let name = below.then(|| {
            let (name, pic) = if h.pane { self.pane_face(self.tabs.cur()) } else { self.tab_face(h.id) };
            let tag = div().flex().items_center().gap(s(5.0)).px(s(8.0)).py(s(4.0)).max_w(s(300.0)).rounded(s(t.r_button)).bg(rgb(t.tab)).border_1().border_color(rgb(if h.side.is_some() || into.is_some() { t.accent } else { t.raised_edge })).shadow_md()
                .text_size(s(t.size_list)).text_color(rgb(t.strong)).children(pic.map(|p| self.folder_sign(&p, 14.0))).child(div().min_w_0().truncate().child(name));
            deferred(anchored().position(h.from + point(s(12.0), s(12.0))).snap_to_window_with_margin(px(4.0)).child(tag)).with_priority(3).into_any_element()
        });
        area.into_iter().chain(name).collect()
    }

    #[cfg(test)]
    pub(super) fn tab_place(&self, i: usize) -> Point<Pixels> {
        self.tab_bounds(i).unwrap().center()
    }

    pub(super) fn tab_strip(&mut self, cx: &mut Context<Self>) -> Div {
        let t = th();
        self.tab_moved = false;
        // Collections have names of their own.
        let dirs: Vec<&str> = self.tabs.list.iter().flat_map(|t| &t.panes).map(|v| if places::coll_of(&v.p.folder).is_some() { "" } else { v.p.folder.as_str() }).collect();
        let front: slides::Target = Rc::default();
        let mut above = parents(&dirs, &self.place_name("")).into_iter();
        let tabs: Vec<_> = self.tabs.list.iter().enumerate().map(|(i, tab)| {
            let (id, pinned, on) = (tab.id, tab.pinned, i == self.tabs.at && !self.files_hidden());
            let parts = tab.panes.iter().enumerate().map(|(j, v)| {
                let name = self.place_name(&v.p.folder);
                let above = above.next().filter(|a| !a.is_empty());
                let sign = match places::coll_of(&v.p.folder) {
                    Some(c) => icon(if self.is_auto(c) { "auto" } else { "boxes" }, 13.0, if on { t.dim_on } else { t.dim }).into_any_element(),
                    None => self.folder_sign(&v.p.folder, 14.0),
                };
                let here = on && j == tab.at && tab.panes.len() > 1;
                div().flex().items_center().gap(s(5.0)).px(s(6.0)).py(s(2.0)).rounded(s(t.r_button)).flex_1().min_w_0()
                    .when(here, |d| d.bg(rgb(t.hover)))
                    .child(sign)
                    .child(div().min_w_0().flex()
                        // This gives way first.
                        .children(above.map(|a| div().min_w_0().truncate().quiet(if on { t.dim_on } else { t.dim }).child(a)))
                        .child(div().flex_none().max_w_full().truncate().child(name)))
            });
            let mut row: Vec<AnyElement> = vec![];
            for p in parts {
                if !row.is_empty() {
                    row.push(div().w(px(1.0)).h(s(14.0)).flex_none().bg(rgb(t.raised_edge)).into_any_element());
                }
                row.push(p.into_any_element());
            }
            let full: Vec<_> = tab.panes.iter().map(|v| self.place_text(&v.p.folder)).collect();
            let tab = div()
                .id(("tab", id))
                .when(self.grabbed(&tab_key(id)), |d| d.opacity(0.0))
                .flex()
                .map(tab_size)
                .items_center()
                .gap(s(4.0))
                .pl(s(4.0))
                .pr(s(3.0))
                .rounded_t(s(4.0))
                .text_size(s(t.size_list))
                .text_color(rgb(if on { t.strong } else { t.dim }))
                .when(!on, |d| d.group(LIT).hover(|x| x.bg(rgb(t.side)).text_color(rgb(t.dim_on))))
                .relative()
                .tooltip(tip(full.join("　|　")))
                .children(self.zone(&tab.panes[tab.at].p.folder, cx))
                .children(pinned.then(|| div().flex_none().pl(s(2.0)).child(icon("pin", 12.0, if on { t.dim_on } else { t.dim }))))
                .children(row)
                .children((!pinned).then(||
                    div().id("close").size(s(24.0)).flex_none().flex().items_center().justify_center().rounded(s(t.r_button)).group(LIT).hover(|x| x.bg(rgb(t.hover)))
                        .child(icon("close", 9.0, if on { t.faint_on } else { t.faint }))
                        .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
                        .on_click(cx.listener(move |m, _, _, cx| m.close_one(id, cx))),
                ))
                .on_mouse_down(MouseButton::Middle, self.middle(Middle::Tab(id), cx))
                .on_mouse_down(MouseButton::Right, cx.listener(move |m, e: &MouseDownEvent, w, cx| {
                    cx.stop_propagation();
                    m.open_context(super::context::On::Tab, vec![id.to_string()], e.position, w, cx)
                }))
                .on_mouse_down(MouseButton::Left, cx.listener(move |m, e: &MouseDownEvent, _, _| m.hold_tab(id, e.position)));
            let tab = self.slides.wrap(tab_key(id), Point::default(), tab);
            let front = front.clone();
            if on { tab.see(move |b| front.set(Some(b))) } else { tab }
        }).collect();
        let add = div().id("add-tab").flex_none().w(s(28.0)).h(s(30.0)).flex().items_center().justify_center().rounded_t(s(4.0)).group(LIT).hover(|x| x.bg(rgb(t.side)))
            .tooltip(tip(self.set.keys.hint("タブを追加", "new-tab"))).child(icon("plus", 13.0, t.dim)).on_click(cx.listener(|m, _, _, cx| m.new_tab(cx)));
        let add = self.slides.wrap("add-tab".into(), Point::default(), add);
        let own = |key: &str, on: bool, d: Stateful<Div>| {
            let (d, front) = (self.slides.wrap(key.into(), Point::default(), d), front.clone());
            if on { d.see(move |b| front.set(Some(b))) } else { d }
        };
        let setup = self.setup.as_ref().map(|x| x.front).map(|on| own(SETUP, on, own_tab("setup-tab", "gear", "設定", on, cx.listener(|m, _, _, cx| m.close_setup(cx))).on_mouse_down(MouseButton::Left, cx.listener(|m, _, w, cx| m.open_setup(None, w, cx)))));
        let ue = (self.ue.open && self.open.is_some()).then(|| own(UE, self.ue_front(), own_tab("ue-tab", "sphere", "UE マテリアル", self.ue_front(), cx.listener(|m, _, _, cx| m.close_materials(cx))).on_mouse_down(MouseButton::Left, cx.listener(|m, _, w, cx| m.open_materials(w, cx)))));
        let open = self.open.is_some();
        let tabs = if open { tabs } else { vec![] };
        // It glides to the tab that comes to the front. While that one is dragged, there is nothing in its place.
        let files = open && !self.files_hidden();
        let color = (!files || !self.grabbed(&tab_key(self.tabs.tab().id))).then_some(t.tab);
        let row = files.then(|| self.tab_scroll.clone());
        self.tab_gone.take_if(|g| g.since.elapsed() > slides::TIME);
        let gone = self.tab_gone.as_ref().map(|g| {
            let (at, from) = (g.at, self.tab_scroll.bounds().origin - point(s(6.0), s(4.0)));
            div().absolute().left(at.left() - from.x).top(at.top() - from.y).w(at.size.width).h(at.size.height).rounded_t(s(4.0)).overflow_hidden().when(g.front, |d| d.bg(rgb(t.tab)))
                .flex().items_center().px(s(24.0)).text_size(s(t.size_list)).text_color(rgb(t.dim)).child(text(g.label.clone()).min_w_0())
                .with_animation(("tab-gone", g.id), Animation::new(slides::TIME), move |d, k| {
                    let left = slides::left(slides::TIME.mul_f32(k));
                    d.w(at.size.width * left).opacity(left)
                })
        });
        // Said outright: from long names the row would reckon a width that its tabs do not take, and leave a gap.
        let wide = tabs.len() as f32 * (TAB_W + 2.0) - 2.0;
        div().relative().flex_none().w_full().h(s(TABS_H)).pt(s(4.0)).px(s(6.0)).flex().gap(s(2.0))
            .children(gone)
            // Below the names of all.
            .child(self.slides.under(FRONT.into(), front, row, color, s(4.0)))
            .child(div().id("tabs").flex_basis(s(wide.max(0.0))).flex_grow_0().flex_shrink(1.0).min_w_0().flex().gap(s(2.0)).overflow_x_scroll().track_scroll(&self.tab_scroll).relative().children(tabs))
            .children(ue)
            .children(setup)
            .children(open.then_some(add))
            .children(open.then(|| div().flex_1()))
            .children(open.then(|| self.space_button(cx)))
    }
}

const TAB_W: f32 = 200.0;

/// A tab that shows no folder. It stays right of the others.
fn own_tab(id: &'static str, sign: &'static str, name: &'static str, on: bool, close: impl Fn(&ClickEvent, &mut Window, &mut App) + 'static) -> Stateful<Div> {
    let t = th();
    div().id(id).map(tab_size).flex().items_center().gap(s(5.0)).pl(s(10.0)).pr(s(3.0)).rounded_t(s(4.0)).text_size(s(t.size_list)).text_color(rgb(if on { t.strong } else { t.dim })).cursor_pointer()
        .when(!on, |d| d.group(LIT).hover(|x| x.bg(rgb(t.side)).text_color(rgb(t.dim_on))))
        .child(icon(sign, 13.0, if on { t.dim_on } else { t.dim })).child(text(name).flex_1().min_w_0())
        .child(
            div().id("close-own").size(s(24.0)).flex_none().flex().items_center().justify_center().rounded(s(t.r_button)).group(LIT).hover(|x| x.bg(rgb(t.hover))).child(icon("close", 9.0, if on { t.faint_on } else { t.faint }))
                .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
                .on_click(close),
        )
}

/// All tabs are as wide as each other, and get narrower when there are many.
fn tab_size(d: Stateful<Div>) -> Stateful<Div> {
    d.h(s(30.0)).flex_basis(s(TAB_W)).flex_grow_0().flex_shrink(1.0).min_w(s(110.0))
}

#[cfg(test)]
mod tests {
    use super::*;
    use core::prelude::v1::test;

    #[test]
    fn sides_of_a_pane() {
        let b = Bounds::new(point(px(100.0), px(100.0)), size(px(1000.0), px(400.0)));
        let of = |x: f32, y: f32| Side::of(b, point(px(x), px(y)));
        assert_eq!([of(110.0, 110.0), of(590.0, 300.0), of(610.0, 300.0), of(1090.0, 490.0)], [Some(Side::Left), Some(Side::Left), Some(Side::Right), Some(Side::Right)]);
        assert_eq!([of(600.0, 110.0), of(600.0, 490.0), of(50.0, 200.0), of(600.0, 90.0)], [Some(Side::Above), Some(Side::Below), None, None]);
        assert_eq!(Side::Right.half(b), Bounds::new(point(px(600.0), px(100.0)), size(px(500.0), px(400.0))));
        assert_eq!(Side::Above.half(b), Bounds::new(point(px(100.0), px(100.0)), size(px(1000.0), px(200.0))));
    }

    #[test]
    fn same_names_in_tabs() {
        let of = |v: &[&str]| parents(v, "Proj").join("|");
        assert_eq!(of(&["Ruins/Tex", "Rocks", "Forest/tex"]), "Ruins/||Forest/");
        // The same folder twice needs nothing; one at the top is in the project.
        assert_eq!(of(&["Ruins/Tex", "Ruins/Tex", ""]), "||");
        assert_eq!(of(&["Tex", "Ruins/Tex"]), "Proj/|Ruins/");
        assert_eq!(of(&["A/Env/Tex", "B/Env/Tex", "C/Tex"]), "A/Env/|B/Env/|C/");
        assert_eq!(of(&["C:/Lib/Tex", "Tex"]), "Lib/|Proj/");
    }
}
