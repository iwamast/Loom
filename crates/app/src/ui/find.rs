//! Search box, filters and sorting.
use super::frame::{button, choice, icon_button, tip};
use super::*;
use clio_catalog::{Scope, SortKey};

pub(super) const SORTS: [(SortKey, &str); 6] = [
    (SortKey::Name, "名前"),
    (SortKey::Modified, "更新日時"),
    (SortKey::Size, "サイズ"),
    (SortKey::Resolution, "解像度"),
    (SortKey::Triangles, "ポリゴン数"),
    (SortKey::Type, "種類"),
];

impl Main {
    pub(super) fn refilter(&mut self, cx: &mut Context<Self>) {
        self.leave_setup();
        self.tabs.cur().to_top();
        self.list_pane(self.tabs.tab().at);
        cx.notify();
    }

    /// The search and the filters.
    pub(super) fn clear_filter(&mut self, cx: &mut Context<Self>) {
        let v = self.tabs.cur_mut();
        let on = std::mem::take(&mut v.query).active() | std::mem::take(&mut v.filter).active();
        self.sync_search(cx);
        // Listing many files twice on the way to another folder would be felt.
        if on {
            self.refilter(cx);
        }
    }

    /// Back to what the filters show.
    pub(super) fn stop_search(&mut self, cx: &mut Context<Self>) {
        self.tabs.cur_mut().query = Filter::default();
        self.sync_search(cx);
        self.refilter(cx);
    }

    /// Lists again when files got properties that the filter or the order depends on.
    pub(super) fn relist_soon(&mut self, cx: &mut Context<Self>) {
        let needed = self.tabs.tab().panes.iter().any(|v| v.asks().0.waits() || places::coll_of(&v.p.folder).is_some_and(|c| c.parse::<u64>().is_ok() && self.is_auto(c)) || v.filters_open && self.mine.list.iter().any(filter::by_meta) || matches!(v.p.sort, SortKey::Resolution | SortKey::Triangles));
        if !std::mem::take(&mut self.meta_changed) || !needed || self.relisting {
            return;
        }
        self.relisting = true;
        cx.spawn(async move |this, cx| {
            cx.background_executor().timer(Duration::from_millis(300)).await;
            let _ = this.update(cx, |m, cx| {
                m.relisting = false;
                m.relist();
                cx.notify();
            });
        })
        .detach();
    }

    /// Leaves the search and shows a file in its own folder.
    pub(super) fn show_in_folder(&mut self, rel: String, window: &Window, cx: &mut Context<Self>) {
        self.clear_filter(cx);
        self.go(rel.rsplit_once('/').map_or("", |(d, _)| d).to_string(), cx);
        self.tabs.cur_mut().anchor = Some(rel);
        self.step(0, false, window, cx);
    }

    /// Keys while typing in the search box, after the box itself had its turn.
    pub(super) fn search_key(&mut self, e: &KeyDownEvent, window: &mut Window, cx: &mut Context<Self>) {
        if self.search.read(cx).composing() {
            return;
        }
        match e.keystroke.key.as_str() {
            "escape" if !self.tabs.cur().query.text.is_empty() => self.search.update(cx, |s, cx| s.set_text("", cx)),
            "tab" => self.enter_finder(e.keystroke.modifiers.shift, window, cx),
            "escape" => {
                self.close_finder(cx);
                window.focus(&self.focus, cx);
            }
            "enter" | "down" => {
                self.close_finder(cx);
                window.focus(&self.focus, cx);
                if self.tabs.cur().anchor.is_none() {
                    self.step(0, false, window, cx);
                }
            }
            _ => return,
        }
        cx.stop_propagation();
    }

    /// Tags are searched for: they lead to files anywhere, while the filters are about the folder.
    pub(super) fn toggle_tag_filter(&mut self, tag: &str, cx: &mut Context<Self>) {
        if !self.tabs.cur_mut().query.tags.remove(tag) {
            self.tabs.cur_mut().query.tags.insert(tag.to_string());
        }
        self.refilter(cx);
    }

    /// Clicking the current key again turns the order around.
    pub(super) fn sort_by(&mut self, key: SortKey, cx: &mut Context<Self>) {
        // Newest and largest first is what one usually looks for.
        let down = if self.tabs.cur().p.sort == key { !self.tabs.cur().p.descending } else { !matches!(key, SortKey::Name | SortKey::Type) };
        self.sort_now(key, down, cx);
    }

    pub(super) fn search_box(&mut self, window: &Window, cx: &mut Context<Self>) -> Div {
        let t = th();
        let folder = self.place_name(&self.tabs.cur().p.folder);
        let hint = match self.tabs.cur().p.scope() {
            Scope::Folder => self.set.keys.hint(&format!("{folder} を検索"), "search-folder"),
            Scope::Below => self.set.keys.hint(&format!("{folder} とサブフォルダを検索"), "search-below"),
            Scope::Project => self.set.keys.hint("ライブラリ全体を検索", "search-all"),
        };
        self.search.update(cx, |x, _| x.placeholder = hint.into());
        let focused = self.search.read(cx).focus.is_focused(window);
        let v = self.tabs.cur();
        let found = v.searching().then(|| {
            let more = finder::conditions(&v.query);
            let more = (!more.is_empty()).then(|| div().id("asked").px(s(6.0)).rounded(s(3.0)).bg(rgb(t.selected)).text_color(rgb(t.dim_on)).tooltip(tip(more.join("、"))).child(format!("条件 {}", v.query.count())));
            div().flex_none().flex().items_center().text_size(s(t.size_small)).gap(s(6.0)).quiet(t.dim).children(more).child(format!("{} 件", listing::thousands(self.tabs.cur().items.len() as u64)))
                .child(icon_button("clear-text", "close", "検索をやめる", false).on_click(cx.listener(|m, _, _, cx| m.stop_search(cx))))
        });
        let (at, open) = (self.search_at.clone(), self.finder.open);
        let field = div()
            .w_full()
            .h(s(28.0))
            .pl(s(10.0))
            .pr(s(2.0))
            .occlude()
            .capture_any_mouse_down(cx.listener(|m, _, _, cx| {
                m.close_quick(cx);
                m.show_finder(cx);
            }))
            .child(canvas(move |b, _, _| at.set(b), |_, _, _, _| {}).absolute().size_full())
            .flex()
            .items_center()
            .gap(s(8.0))
            .rounded(s(4.0))
            .bg(rgb(t.window))
            .border_1()
            .border_color(rgb(if focused { t.focus } else if open { t.accent } else { t.raised_edge }))
            .text_size(s(t.size_list))
            .text_color(rgb(t.item))
            .child(icon("search", 14.0, t.faint))
            .child(div().flex_1().min_w_0().h_full().child(self.search.clone()))
            .children(found);
        div().w_full().max_w(s(520.0)).relative().child(field).children(self.finder_panel(window, cx))
    }

    /// `short` leaves out the name for want of room.
    pub(super) fn sort_menu(&self, i: usize, short: bool, cx: &mut Context<Self>) -> Div {
        let (key, down) = (self.tabs.pane(i).p.sort, self.tabs.pane(i).p.descending);
        let name = SORTS.iter().find(|x| x.0 == key).map_or("", |x| x.1);
        let list = self.popup(self.menu_in(i, Menu::Sort), true, 170.0, |cx| {
            let mut rows: Vec<_> = SORTS.iter().enumerate().map(|(i, &(k, name))| {
                choice(("sort", i), name, k == key).on_click(cx.listener(move |m, _, _, cx| {
                    m.menu = Menu::None;
                    if m.tabs.cur().p.sort != k {
                        m.sort_by(k, cx);
                    }
                    cx.notify();
                })).into_any_element()
            }).collect();
            rows.push(div().h(px(1.0)).my(s(4.0)).bg(rgb(th().raised_edge)).into_any_element());
            for (i, (name, d)) in [("昇順 ▴", false), ("降順 ▾", true)].into_iter().enumerate() {
                rows.push(choice(("direction", i), name, down == d).on_click(cx.listener(move |m, _, _, cx| {
                    m.menu = Menu::None;
                    m.sort_now(m.tabs.cur().p.sort, d, cx);
                })).into_any_element());
            }
            rows
        }, cx);
        let title = format!("{name} {}", if down { "▾" } else { "▴" });
        let b = if short { icon_button("sort-by", "sort", format!("並び順: {title}"), false) } else { button("sort-by", title).tooltip(tip(self.set.keys.hint("並び順", "sort"))) };
        let b = b.on_click(cx.listener(|m, _, _, cx| m.toggle_menu(Menu::Sort, cx)));
        div().relative().flex_none().child(b).children(list)
    }

    /// Menus of a pane open only in the one being worked in.
    fn menu_in(&self, pane: usize, menu: Menu) -> bool {
        self.menu == menu && pane == self.tabs.tab().at
    }
}
