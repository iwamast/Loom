//! Search box, filters and sorting.
use super::frame::{button, choice, icon_button, tip};
use super::*;
use crate::filter::{KINDS, RES, TRIS};
use clio_catalog::SortKey;

const SORTS: [(SortKey, &str); 6] = [
    (SortKey::Name, "名前"),
    (SortKey::Modified, "更新日時"),
    (SortKey::Size, "サイズ"),
    (SortKey::Resolution, "解像度"),
    (SortKey::Triangles, "ポリゴン数"),
    (SortKey::Type, "種類"),
];

impl Main {
    pub(super) fn refilter(&mut self, cx: &mut Context<Self>) {
        self.tabs.cur().to_top();
        self.list_pane(self.tabs.tab().at);
        cx.notify();
    }

    pub(super) fn clear_filter(&mut self, cx: &mut Context<Self>) {
        self.tabs.cur_mut().filter = Default::default();
        self.sync_search(cx);
        self.refilter(cx);
    }

    /// Lists again when files got properties that the filter or the order depends on.
    pub(super) fn relist_soon(&mut self, cx: &mut Context<Self>) {
        let needed = self.tabs.tab().panes.iter().any(|v| v.filter.by_meta() || matches!(v.p.sort, SortKey::Resolution | SortKey::Triangles));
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

    pub(super) fn focus_search(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.menu = Menu::None;
        self.search.update(cx, |s, cx| {
            window.focus(&s.focus, cx);
            s.select_all(cx);
        });
        cx.notify();
    }

    /// Keys while typing in the search box, after the box itself had its turn.
    pub(super) fn search_key(&mut self, e: &KeyDownEvent, window: &mut Window, cx: &mut Context<Self>) {
        if self.search.read(cx).composing() {
            return;
        }
        match e.keystroke.key.as_str() {
            "escape" if !self.tabs.cur().filter.text.is_empty() => self.search.update(cx, |s, cx| s.set_text("", cx)),
            "escape" => window.focus(&self.focus, cx),
            "enter" | "down" => {
                window.focus(&self.focus, cx);
                if self.tabs.cur().anchor.is_none() {
                    self.step(0, false, window, cx);
                }
            }
            _ => return,
        }
        cx.stop_propagation();
    }

    pub(super) fn toggle_tag_filter(&mut self, tag: &str, cx: &mut Context<Self>) {
        if !self.tabs.cur_mut().filter.tags.remove(tag) {
            self.tabs.cur_mut().filter.tags.insert(tag.to_string());
        }
        self.refilter(cx);
    }

    /// Clicking the current key again turns the order around.
    pub(super) fn sort_by(&mut self, key: SortKey, cx: &mut Context<Self>) {
        // Newest and largest first is what one usually looks for.
        self.tabs.cur_mut().p.descending = if self.tabs.cur().p.sort == key { !self.tabs.cur().p.descending } else { !matches!(key, SortKey::Name | SortKey::Type) };
        self.tabs.cur_mut().p.sort = key;
        self.refilter(cx);
    }

    pub(super) fn search_box(&mut self, window: &Window, cx: &mut Context<Self>) -> Div {
        let t = th();
        let folder = self.tabs.cur().p.folder.rsplit('/').next().unwrap_or_default();
        let folder = if folder.is_empty() { "プロジェクト全体".to_string() } else { format!("「{folder}」") };
        let below = if self.tabs.cur().p.deep && !self.tabs.cur().p.folder.is_empty() { "以下" } else { "" };
        self.search.update(cx, |x, _| x.placeholder = format!("{folder}{below}を検索（Ctrl+F）").into());
        let focused = self.search.read(cx).focus.is_focused(window);
        let found = (!self.tabs.cur().filter.text.is_empty()).then(|| {
            div().flex_none().flex().items_center().text_size(s(t.size_small)).text_color(rgb(t.dim)).child(format!("{} 件", listing::thousands(self.tabs.cur().items.len() as u64)))
                .child(icon_button("clear-text", "close", "検索をやめる（Esc）", false).on_click(cx.listener(|m, _, _, cx| m.search.update(cx, |x, cx| x.set_text("", cx)))))
        });
        div()
            .w_full()
            .max_w(s(520.0))
            .h(s(28.0))
            .pl(s(10.0))
            .pr(s(2.0))
            .occlude()
            .capture_any_mouse_down(cx.listener(|m, _, _, cx| m.close_quick(cx)))
            .flex()
            .items_center()
            .gap(s(8.0))
            .rounded(s(4.0))
            .bg(rgb(t.window))
            .border_1()
            .border_color(rgb(if focused { t.focus } else { t.raised_edge }))
            .text_size(s(t.size_list))
            .text_color(rgb(t.item))
            .child(icon("search", 14.0, t.faint))
            .child(div().flex_1().min_w_0().h_full().child(self.search.clone()))
            .children(found)
    }

    /// The row of filters below the pane's toolbar.
    pub(super) fn filter_bar(&self, i: usize, cx: &mut Context<Self>) -> Div {
        let t = th();
        let mut bar = div().flex_none().flex().flex_wrap().items_center().gap(s(6.0)).px(s(8.0)).py(s(4.0)).bg(rgb(t.pane)).border_b_1().border_color(rgb(t.edge));
        bar = bar.child(lit(button("deep", "サブフォルダも"), self.tabs.pane(i).p.deep).tooltip(tip("検索と絞り込みで、下のフォルダの中も探す")).on_click(cx.listener(|m, _, _, cx| {
            m.tabs.cur_mut().p.deep = !m.tabs.cur().p.deep;
            m.refilter(cx);
        })));
        for (n, k) in KINDS.into_iter().enumerate() {
            bar = bar.child(lit(button(("kind", n), k), self.tabs.pane(i).filter.kinds & 1 << n != 0).on_click(cx.listener(move |m, _, _, cx| {
                m.tabs.cur_mut().filter.kinds ^= 1 << n;
                m.refilter(cx);
            })));
        }
        let res = self.choices(i, Menu::Res, "解像度", &RES, self.tabs.pane(i).filter.res, |f| &mut f.res, cx);
        let tris = self.choices(i, Menu::Tris, "ポリゴン数", &TRIS, self.tabs.pane(i).filter.tris, |f| &mut f.tris, cx);
        let clear = self.tabs.pane(i).filter.active().then(|| button("clear", "条件をクリア").on_click(cx.listener(|m, _, _, cx| m.clear_filter(cx))));
        bar.child(res).child(tris).child(self.tag_menu(i, cx)).children(clear)
    }

    /// A button that opens a list of choices, several of which may be on.
    fn choices(&self, pane: usize, menu: Menu, label: &'static str, names: &'static [&'static str], mask: u8, field: fn(&mut crate::filter::Filter) -> &mut u8, cx: &mut Context<Self>) -> Div {
        let title = match mask.count_ones() {
            0 => format!("{label} ▾"),
            1 => format!("{label}: {} ▾", names[mask.trailing_zeros() as usize]),
            n => format!("{label}: {n} つ ▾"),
        };
        let list = self.popup(self.menu_in(pane, menu), false, 190.0, |cx| {
            names.iter().enumerate().map(|(i, name)| {
                choice((label, i), *name, mask & 1 << i != 0).on_click(cx.listener(move |m, _, _, cx| {
                    *field(&mut m.tabs.cur_mut().filter) ^= 1 << i;
                    m.refilter(cx);
                })).into_any_element()
            }).collect()
        }, cx);
        self.opener(menu, title, mask != 0, list, cx)
    }

    fn tag_menu(&self, i: usize, cx: &mut Context<Self>) -> Div {
        let on = &self.tabs.pane(i).filter.tags;
        let title = match on.len() {
            0 => "タグ ▾".to_string(),
            1 => format!("タグ: {} ▾", on.first().unwrap()),
            n => format!("タグ: {n} つ ▾"),
        };
        let list = self.popup(self.menu_in(i, Menu::Tags), false, 210.0, |cx| {
            // A chosen tag stays listed even when nothing carries it any more.
            let all: std::collections::BTreeSet<_> = self.marks.all_tags().union(on).cloned().collect();
            let mut rows: Vec<_> = all.into_iter().enumerate().map(|(i, tag)| {
                choice(("tag", i), tag.clone(), on.contains(&tag)).on_click(cx.listener(move |m, _, _, cx| m.toggle_tag_filter(&tag, cx))).into_any_element()
            }).collect();
            if rows.is_empty() {
                rows.push(div().px(s(8.0)).py(s(4.0)).text_color(rgb(th().dim)).child("タグはまだありません。ファイルを選んで T で付けられます").into_any_element());
            }
            rows
        }, cx);
        self.opener(Menu::Tags, title, !on.is_empty(), list, cx)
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
                    m.tabs.cur_mut().p.descending = d;
                    m.menu = Menu::None;
                    m.refilter(cx);
                })).into_any_element());
            }
            rows
        }, cx);
        let title = format!("{name} {}", if down { "▾" } else { "▴" });
        let b = if short { icon_button("sort-by", "sort", format!("並び順: {title}"), false) } else { button("sort-by", title).tooltip(tip("並び順")) };
        let b = b.on_click(cx.listener(|m, _, _, cx| m.toggle_menu(Menu::Sort, cx)));
        div().relative().flex_none().child(b).children(list)
    }

    /// Menus of a pane open only in the one being worked in.
    fn menu_in(&self, pane: usize, menu: Menu) -> bool {
        self.menu == menu && pane == self.tabs.tab().at
    }

    fn opener(&self, menu: Menu, title: String, active: bool, list: Option<Div>, cx: &mut Context<Self>) -> Div {
        let b = lit(button(("menu", menu as usize), title), active).on_click(cx.listener(move |m, _, _, cx| m.toggle_menu(menu, cx)));
        div().relative().flex_none().child(b).children(list)
    }
}

/// Marks a button that is switched on.
fn lit(b: Stateful<Div>, on: bool) -> Stateful<Div> {
    b.when(on, |b| b.bg(rgb(th().selected)).border_color(rgb(th().accent)))
}
