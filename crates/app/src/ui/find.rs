//! The bar below the header: search box, filters and sorting.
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
const ON: u32 = 0x4d6a86;

impl Main {
    /// The list may hold files from below the current folder.
    pub(super) fn flat(&self) -> bool {
        self.filter.active() && self.prefs.deep
    }

    pub(super) fn refilter(&mut self, cx: &mut Context<Self>) {
        self.scroll.0.borrow().base_handle.set_offset(point(px(0.0), px(0.0)));
        self.relist();
        cx.notify();
    }

    pub(super) fn clear_filter(&mut self, cx: &mut Context<Self>) {
        self.filter = Default::default();
        // Reports back as a change of text, which lists everything again.
        self.search.update(cx, |s, cx| s.set_text("", cx));
        self.refilter(cx);
    }

    /// Lists again when files got properties that the filter or the order depends on.
    pub(super) fn relist_soon(&mut self, cx: &mut Context<Self>) {
        let needed = self.filter.by_meta() || matches!(self.prefs.sort, SortKey::Resolution | SortKey::Triangles);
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
        self.anchor = Some(rel);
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
            "escape" if !self.filter.text.is_empty() => self.search.update(cx, |s, cx| s.set_text("", cx)),
            "escape" => window.focus(&self.focus, cx),
            "enter" | "down" => {
                window.focus(&self.focus, cx);
                if self.anchor.is_none() {
                    self.step(0, false, window, cx);
                }
            }
            _ => return,
        }
        cx.stop_propagation();
    }

    pub(super) fn find_bar(&mut self, cx: &mut Context<Self>) -> Div {
        let folder = self.prefs.folder.rsplit('/').next().unwrap_or_default();
        let folder = if folder.is_empty() { "プロジェクト全体".to_string() } else { format!("「{folder}」") };
        let below = if self.prefs.deep && !self.prefs.folder.is_empty() { "以下" } else { "" };
        self.search.update(cx, |s, _| s.placeholder = format!("{folder}{below}を検索（Ctrl+F）").into());
        let on = |b: Stateful<Div>, active: bool| b.when(active, |b| b.bg(rgb(ON)));
        let field = div()
            .w(px(300.0))
            .min_w(px(120.0))
            .h(px(22.0))
            .px(px(6.0))
            .flex()
            .items_center()
            .gap(px(4.0))
            .rounded(px(3.0))
            .bg(rgb(BG))
            .border_1()
            .border_color(rgb(if self.filter.text.is_empty() { 0x444444 } else { ON }))
            .capture_any_mouse_down(cx.listener(|m, _, _, cx| {
                m.menu = Menu::None;
                cx.notify();
            }))
            .child(div().flex_1().min_w_0().h_full().child(self.search.clone()));
        let mut bar = div()
            .h(px(32.0))
            .flex_none()
            .flex()
            .items_center()
            .gap(px(6.0))
            .px(px(8.0))
            .bg(rgb(PANEL))
            .border_b_1()
            .border_color(rgb(LINE))
            .child(field)
            .child(on(button("deep", "サブフォルダも"), self.prefs.deep).on_click(cx.listener(|m, _, _, cx| {
                m.prefs.deep = !m.prefs.deep;
                m.refilter(cx);
            })))
            .child(div().w(px(6.0)));
        for (i, k) in KINDS.into_iter().enumerate() {
            bar = bar.child(on(button(("kind", i), k), self.filter.kinds & 1 << i != 0).on_click(cx.listener(move |m, _, _, cx| {
                m.filter.kinds ^= 1 << i;
                m.refilter(cx);
            })));
        }
        let res = self.choices(Menu::Res, "解像度", &RES, self.filter.res, |f| &mut f.res, cx);
        let tris = self.choices(Menu::Tris, "ポリゴン数", &TRIS, self.filter.tris, |f| &mut f.tris, cx);
        let clear = self.filter.active().then(|| button("clear", "条件をクリア").on_click(cx.listener(|m, _, _, cx| m.clear_filter(cx))));
        bar.child(res).child(tris).child(self.tag_menu(cx)).children(clear).child(div().flex_1()).child(self.sort_menu(cx))
    }

    /// A button that opens a list of choices, several of which may be on.
    fn choices(&self, menu: Menu, label: &'static str, names: &[&'static str], mask: u8, field: fn(&mut crate::filter::Filter) -> &mut u8, cx: &mut Context<Self>) -> Div {
        let title = match mask.count_ones() {
            0 => format!("{label} ▾"),
            1 => format!("{label}: {} ▾", names[mask.trailing_zeros() as usize]),
            n => format!("{label}: {n} つ ▾"),
        };
        let rows = names.iter().enumerate().map(|(i, name)| {
            choice((label, i), *name, mask & 1 << i != 0).on_click(cx.listener(move |m, _, _, cx| {
                *field(&mut m.filter) ^= 1 << i;
                m.refilter(cx);
            }))
        });
        let rows: Vec<_> = rows.collect();
        self.dropdown(menu, title, mask != 0, false, rows, cx)
    }

    fn tag_menu(&self, cx: &mut Context<Self>) -> Div {
        let on = &self.filter.tags;
        let title = match on.len() {
            0 => "タグ ▾".to_string(),
            1 => format!("タグ: {} ▾", on.first().unwrap()),
            n => format!("タグ: {n} つ ▾"),
        };
        if self.menu != Menu::Tags {
            return self.dropdown(Menu::Tags, title, !on.is_empty(), false, vec![], cx);
        }
        // A chosen tag stays listed even when nothing carries it any more.
        let all: std::collections::BTreeSet<_> = self.marks.all_tags().union(on).cloned().collect();
        let mut rows: Vec<_> = all.into_iter().enumerate().map(|(i, t)| {
            choice(("tag", i), t.clone(), on.contains(&t)).on_click(cx.listener(move |m, _, _, cx| {
                if !m.filter.tags.remove(&t) {
                    m.filter.tags.insert(t.clone());
                }
                m.refilter(cx);
            }))
        }).collect();
        if rows.is_empty() {
            rows.push(div().id("no-tags").px(px(8.0)).py(px(4.0)).text_color(rgb(DIM)).child("タグはまだありません。ファイルを選んで T で付けられます"));
        }
        self.dropdown(Menu::Tags, title, !on.is_empty(), false, rows, cx)
    }

    fn sort_menu(&self, cx: &mut Context<Self>) -> Div {
        let (key, down) = (self.prefs.sort, self.prefs.descending);
        let name = SORTS.iter().find(|s| s.0 == key).map_or("", |s| s.1);
        let mut rows: Vec<_> = SORTS.iter().enumerate().map(|(i, &(k, name))| {
            choice(("sort", i), name, k == key).on_click(cx.listener(move |m, _, _, cx| {
                // Newest and largest first is what one usually looks for.
                m.prefs.descending = !matches!(k, SortKey::Name | SortKey::Type);
                m.prefs.sort = k;
                m.menu = Menu::None;
                m.refilter(cx);
            }))
        }).collect();
        for (i, (name, d)) in [("昇順 ▲", false), ("降順 ▼", true)].into_iter().enumerate() {
            let row = choice(("direction", i), name, down == d).when(i == 0, |r| r.border_t_1().border_color(rgb(0x4a4a4a)));
            rows.push(row.on_click(cx.listener(move |m, _, _, cx| {
                m.prefs.descending = d;
                m.menu = Menu::None;
                m.refilter(cx);
            })));
        }
        self.dropdown(Menu::Sort, format!("並び順: {name} {}", if down { "▼" } else { "▲" }), false, true, rows, cx)
    }

    fn dropdown(&self, menu: Menu, title: String, active: bool, right: bool, rows: Vec<Stateful<Div>>, cx: &mut Context<Self>) -> Div {
        let b = button(("menu", menu as usize), title).when(active, |b| b.bg(rgb(ON))).on_click(cx.listener(move |m, _, _, cx| {
            m.menu = if m.menu == menu { Menu::None } else { menu };
            cx.notify();
        }));
        let list = (self.menu == menu).then(|| {
            let list = div().id("menu-list").max_h(px(420.0)).overflow_y_scroll().absolute().top(px(26.0)).w(px(190.0)).py(px(4.0)).occlude().bg(rgb(BAR)).border_1();
            let list = list.border_color(rgb(0x4a4a4a)).rounded(px(4.0)).shadow_lg().children(rows);
            deferred(if right { list.right_0() } else { list.left_0() })
        });
        div().relative().flex_none().child(b).children(list)
    }
}

fn choice(id: impl Into<ElementId>, name: impl Into<SharedString>, on: bool) -> Stateful<Div> {
    div()
        .id(id)
        .flex()
        .gap(px(6.0))
        .px(px(8.0))
        .py(px(4.0))
        .hover(|s| s.bg(rgb(HOVER)))
        .cursor_pointer()
        .child(div().w(px(12.0)).flex_none().child(if on { "✓" } else { "" }))
        .child(text(name).min_w_0())
}
