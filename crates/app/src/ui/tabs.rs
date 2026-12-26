//! Browser tabs, splitting into two panes, and going back and forth between folders.
use super::frame::{Drag, tip};
use super::*;

pub(super) const TABS_H: f32 = 34.0;

impl Main {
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

    fn change_tabs(&mut self, f: impl FnOnce(&mut work::Tabs), cx: &mut Context<Self>) {
        let t = std::time::Instant::now();
        self.close_quick(cx);
        f(&mut self.tabs);
        self.switched(t, cx);
    }

    /// A folder in a tab of its own, beside the current one.
    pub(super) fn open_tab(&mut self, folder: String, cx: &mut Context<Self>) {
        self.change_tabs(|t| {
            t.add();
            t.cur_mut().go(folder);
        }, cx);
    }

    pub(super) fn close_tab(&mut self, cx: &mut Context<Self>) {
        let id = self.tabs.tab().id;
        self.change_tabs(|t| t.close(id), cx);
    }

    pub(super) fn split(&mut self, vertical: bool, cx: &mut Context<Self>) {
        self.change_tabs(|t| t.tab_mut().split(vertical), cx);
    }

    pub(super) fn close_pane(&mut self, cx: &mut Context<Self>) {
        self.change_tabs(|t| t.tab_mut().close_pane(), cx);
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
        let tabs: Vec<_> = self.tabs.list.iter().enumerate().map(|(i, tab)| {
            let (id, on) = (tab.id, i == self.tabs.at);
            let parts = tab.panes.iter().enumerate().map(|(j, v)| {
                let name = self.place_name(&v.p.folder);
                let sign = match places::coll_of(&v.p.folder) {
                    Some(c) => icon(if self.is_auto(c) { "auto" } else { "boxes" }, 13.0, t.dim),
                    None => icon("folder", 14.0, self.tint(&v.p.folder)),
                };
                let here = on && j == tab.at && tab.panes.len() > 1;
                div().flex().items_center().gap(s(5.0)).px(s(6.0)).py(s(2.0)).rounded(s(t.r_button)).max_w(s(170.0))
                    .when(here, |d| d.bg(rgb(t.hover)))
                    .child(sign)
                    .child(div().min_w_0().truncate().child(name))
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
                .flex_none()
                .h(s(30.0))
                .flex()
                .items_center()
                .gap(s(4.0))
                .pl(s(4.0))
                .pr(s(3.0))
                .rounded_t(s(4.0))
                .text_size(s(t.size_list))
                .text_color(rgb(if on { t.strong } else { t.dim }))
                .when(on, |d| d.bg(rgb(t.band)))
                .when(!on, |d| d.hover(|x| x.bg(rgb(t.side))))
                .relative()
                .tooltip(tip(full.join("　|　")))
                .children(self.zone(&tab.panes[tab.at].p.folder, cx))
                .children(row)
                .child(
                    div().id("close").size(s(24.0)).flex_none().flex().items_center().justify_center().rounded(s(t.r_button)).hover(|x| x.bg(rgb(t.hover)))
                        .child(icon("close", 9.0, t.faint))
                        .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
                        .on_click(cx.listener(move |m, _, _, cx| m.change_tabs(|t| t.close(id), cx))),
                )
                .on_mouse_down(MouseButton::Left, cx.listener(move |m, _, _, cx| {
                    m.drag = Some(Drag::Tab);
                    if let Some(i) = m.tabs.list.iter().position(|t| t.id == id).filter(|i| *i != m.tabs.at) {
                        m.change_tabs(|t| t.at = i, cx);
                    }
                }))
        }).collect();
        let add = div().id("add-tab").flex_none().w(s(28.0)).h(s(30.0)).flex().items_center().justify_center().rounded_t(s(4.0)).hover(|x| x.bg(rgb(t.side)))
            .tooltip(tip("タブを追加")).child(icon("plus", 13.0, t.dim)).on_click(cx.listener(|m, _, _, cx| m.change_tabs(|t| t.add(), cx)));
        div().flex_none().w_full().h(s(TABS_H)).pt(s(4.0)).px(s(6.0)).flex().gap(s(2.0))
            .child(div().id("tabs").min_w_0().flex().gap(s(2.0)).overflow_x_scroll().track_scroll(&self.tab_scroll).children(tabs))
            .child(add)
    }
}
