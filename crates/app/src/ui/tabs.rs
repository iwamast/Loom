//! Browser tabs, splitting into two panes, and going back and forth between folders.
use super::frame::{text, Drag, tip};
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
        self.recall();
        self.reveal();
        self.list_pane(self.tabs.tab().at);
        self.build_tree();
        cx.notify();
    }

    /// Unfolds the tree down to the current folder.
    fn reveal(&mut self) {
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
        let t = self.tabs.cur().filter.text.clone();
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
        self.tab_scroll.scroll_to_item(self.tabs.at);
        cx.notify();
    }

    fn change_tabs(&mut self, f: impl FnOnce(&mut Self), cx: &mut Context<Self>) {
        let t = std::time::Instant::now();
        self.close_quick(cx);
        self.leave_setup();
        f(self);
        self.switched(t, cx);
    }

    /// A folder in a tab of its own, beside the current one.
    pub(super) fn open_tab(&mut self, folder: String, cx: &mut Context<Self>) {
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
        self.close_one(self.tabs.tab().id, cx);
    }

    fn close_one(&mut self, id: usize, cx: &mut Context<Self>) {
        let front = self.setup_front();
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

    /// Moves the current tab along with the mouse.
    pub(super) fn drag_tab(&mut self, x: Pixels, cx: &mut Context<Self>) {
        // Places are known only after the moved tab has been drawn.
        if self.tab_moved {
            return;
        }
        let bounds: Option<Vec<_>> = (0..self.tabs.list.len()).map(|i| self.tab_scroll.bounds_for_item(i)).map(|b| b.map(|b| (f32::from(b.left()), f32::from(b.size.width)))).collect();
        let Some(bounds) = bounds else { return };
        let to = work::drop_place(&bounds, self.tabs.at, f32::from(x - self.tab_scroll.offset().x));
        if to != self.tabs.at {
            let t = self.tabs.list.remove(self.tabs.at);
            self.tabs.list.insert(to, t);
            self.tabs.at = to;
            self.tab_moved = true;
            self.tab_scroll.scroll_to_item(to);
            cx.notify();
        }
    }

    pub(super) fn tab_strip(&mut self, cx: &mut Context<Self>) -> Div {
        let t = th();
        self.tab_moved = false;
        // Collections have names of their own.
        let dirs: Vec<&str> = self.tabs.list.iter().flat_map(|t| &t.panes).map(|v| if places::coll_of(&v.p.folder).is_some() { "" } else { v.p.folder.as_str() }).collect();
        let mut above = parents(&dirs, &self.place_name("")).into_iter();
        let tabs: Vec<_> = self.tabs.list.iter().enumerate().map(|(i, tab)| {
            let (id, on) = (tab.id, i == self.tabs.at && !self.setup_front());
            let parts = tab.panes.iter().enumerate().map(|(j, v)| {
                let name = self.place_name(&v.p.folder);
                let above = above.next().filter(|a| !a.is_empty());
                let sign = match places::coll_of(&v.p.folder) {
                    Some(c) => icon(if self.is_auto(c) { "auto" } else { "boxes" }, 13.0, t.dim),
                    None => icon("folder", 14.0, self.tint(&v.p.folder)),
                };
                let here = on && j == tab.at && tab.panes.len() > 1;
                div().flex().items_center().gap(s(5.0)).px(s(6.0)).py(s(2.0)).rounded(s(t.r_button)).flex_1().min_w_0()
                    .when(here, |d| d.bg(rgb(t.hover)))
                    .child(sign)
                    .child(div().min_w_0().flex()
                        // This gives way first.
                        .children(above.map(|a| div().min_w_0().truncate().text_color(rgb(t.dim)).child(a)))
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
            div()
                .id(("tab", id))
                .flex()
                .map(tab_size)
                .items_center()
                .gap(s(4.0))
                .pl(s(4.0))
                .pr(s(3.0))
                .rounded_t(s(4.0))
                .text_size(s(t.size_list))
                .text_color(rgb(if on { t.strong } else { t.dim }))
                .when(on, |d| d.bg(rgb(t.tab)))
                .when(!on, |d| d.hover(|x| x.bg(rgb(t.side))))
                .relative()
                .tooltip(tip(full.join("　|　")))
                .children(self.zone(&tab.panes[tab.at].p.folder, cx))
                .children(row)
                .child(
                    div().id("close").size(s(24.0)).flex_none().flex().items_center().justify_center().rounded(s(t.r_button)).hover(|x| x.bg(rgb(t.hover)))
                        .child(icon("close", 9.0, t.faint))
                        .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
                        .on_click(cx.listener(move |m, _, _, cx| m.close_one(id, cx))),
                )
                .on_mouse_down(MouseButton::Middle, self.middle(Middle::Tab(id), cx))
                .on_mouse_down(MouseButton::Left, cx.listener(move |m, _, _, cx| {
                    m.drag = Some(Drag::Tab);
                    if let Some(i) = m.tabs.list.iter().position(|t| t.id == id).filter(|i| *i != m.tabs.at || m.setup_front()) {
                        m.change_tabs(|m| m.tabs.at = i, cx);
                    }
                }))
        }).collect();
        let add = div().id("add-tab").flex_none().w(s(28.0)).h(s(30.0)).flex().items_center().justify_center().rounded_t(s(4.0)).hover(|x| x.bg(rgb(t.side)))
            .tooltip(tip(self.set.keys.hint("タブを追加", "new-tab"))).child(icon("plus", 13.0, t.dim)).on_click(cx.listener(|m, _, _, cx| m.new_tab(cx)));
        let setup = self.setup.as_ref().map(|x| {
            let on = x.front;
            div().id("setup-tab").map(tab_size).flex().items_center().gap(s(5.0)).pl(s(10.0)).pr(s(3.0)).rounded_t(s(4.0)).text_size(s(t.size_list)).text_color(rgb(if on { t.strong } else { t.dim })).cursor_pointer()
                .when(on, |d| d.bg(rgb(t.tab))).when(!on, |d| d.hover(|x| x.bg(rgb(t.side))))
                .child(icon("gear", 13.0, if on { t.dim_on } else { t.dim })).child(text("設定").flex_1().min_w_0())
                .child(
                    div().id("close-setup").size(s(24.0)).flex_none().flex().items_center().justify_center().rounded(s(t.r_button)).hover(|x| x.bg(rgb(t.hover))).child(icon("close", 9.0, t.faint_on))
                        .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
                        .on_click(cx.listener(|m, _, _, cx| m.close_setup(cx))),
                )
                .on_mouse_down(MouseButton::Left, cx.listener(|m, _, w, cx| m.open_setup(None, w, cx)))
        });
        let open = self.open.is_some();
        let tabs = if open { tabs } else { vec![] };
        div().flex_none().w_full().h(s(TABS_H)).pt(s(4.0)).px(s(6.0)).flex().gap(s(2.0))
            .child(div().id("tabs").min_w_0().flex().gap(s(2.0)).overflow_x_scroll().track_scroll(&self.tab_scroll).children(tabs))
            .children(setup)
            .children(open.then_some(add))
    }
}

/// All tabs are as wide as each other, and get narrower when there are many.
fn tab_size(d: Stateful<Div>) -> Stateful<Div> {
    d.h(s(30.0)).flex_basis(s(200.0)).flex_grow_0().flex_shrink(1.0).min_w(s(110.0))
}

#[cfg(test)]
mod tests {
    use super::*;
    use core::prelude::v1::test;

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
