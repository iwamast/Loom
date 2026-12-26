//! Left side: sections that fold, in one scrolling list.
use super::frame::{band, text, tip};
use super::context::On;
use super::*;

#[derive(Clone, Copy, PartialEq, Debug)]
pub(super) enum Section {
    Favorites,
    Folders,
    Tags,
}

impl Section {
    fn title(self) -> &'static str {
        match self {
            Section::Favorites => "お気に入り",
            Section::Folders => "プロジェクトのフォルダ",
            Section::Tags => "タグ",
        }
    }

    /// Name in the saved layout.
    fn key(self) -> &'static str {
        match self {
            Section::Favorites => "favorites",
            Section::Folders => "folders",
            Section::Tags => "tags",
        }
    }
}

#[derive(Clone, PartialEq, Debug)]
pub(super) enum SideRow {
    Head(Section),
    Hint(&'static str),
    Favorite(String),
    Folder(String),
    Tag(String),
}

/// The part that differs: range in `old` and number of new rows there.
fn change(old: &[SideRow], new: &[SideRow]) -> (Range<usize>, usize) {
    let head = old.iter().zip(new).take_while(|(a, b)| a == b).count();
    let tail = old[head..].iter().rev().zip(new[head..].iter().rev()).take_while(|(a, b)| a == b).count();
    (head..old.len() - tail, new.len() - tail - head)
}

impl Main {
    pub(super) fn build_side(&mut self) {
        let mut v = vec![];
        for sec in [Section::Favorites, Section::Folders, Section::Tags] {
            v.push(SideRow::Head(sec));
            if self.layout.closed.iter().any(|c| c == sec.key()) {
                continue;
            }
            let n = v.len();
            match sec {
                Section::Favorites => v.extend(self.marks.favorites().iter().map(|f| SideRow::Favorite(f.path.clone()))),
                Section::Folders => v.extend(self.tree.iter().map(|r| SideRow::Folder(r.rel.clone()))),
                Section::Tags => v.extend(self.marks.all_tags().iter().cloned().map(SideRow::Tag)),
            }
            if v.len() == n {
                v.push(SideRow::Hint(match sec {
                    Section::Favorites => "選んで Ctrl+D で追加",
                    Section::Folders => "読み込み中…",
                    Section::Tags => "ファイルを選んで T で追加",
                }));
            }
        }
        // Only the changed part is replaced, which keeps the scroll position.
        let (old, new) = change(&self.side, &v);
        self.side_list.splice(old, new);
        // Rows carry an index into the tree; it is found again here once per change.
        self.tree_at = self.tree.iter().enumerate().map(|(i, r)| (r.rel.clone(), i)).collect();
        self.side = v;
    }

    pub(super) fn sidebar(&self, width: f32, cx: &mut Context<Self>) -> Div {
        let t = th();
        let list = self.open.is_some().then(|| list(self.side_list.clone(), cx.processor(|m, i, _, cx| m.side_row(i, cx))).size_full().pb(s(8.0)));
        div().flex_none().w(s(width)).h_full().py(s(4.0)).bg(rgb(t.side)).rounded(s(t.r_panel)).overflow_hidden().text_size(s(t.size_list)).children(list)
    }

    fn side_row(&self, i: usize, cx: &mut Context<Self>) -> AnyElement {
        let t = th();
        let line = |id: (&'static str, usize), on: bool| {
            div()
                .id(id)
                .w_full()
                .relative()
                .h(s(t.side_row))
                .flex()
                .items_center()
                .gap(s(6.0))
                .px(s(10.0))
                .text_color(rgb(t.item))
                .when(on, |d| d.bg(rgb(t.selected)))
                .when(!on, |d| d.hover(|x| x.bg(rgb(t.band))))
        };
        match &self.side[i] {
            SideRow::Head(sec) => {
                let sec = *sec;
                let open = !self.layout.closed.iter().any(|c| c == sec.key());
                let head = band(sec.title()).px(s(8.0)).h(s(28.0)).cursor_pointer();
                // The arrow goes before the title, so the row is put together here.
                div()
                    .w_full()
                    .px(s(6.0))
                    .pb(s(2.0))
                    .pt(s(if i == 0 { 2.0 } else { 8.0 }))
                    .child(
                        div().id(("head", i)).relative().child(head.pl(s(24.0)))
                            .child(div().absolute().left(s(8.0)).top_0().h_full().flex().items_center().child(icon(if open { "down" } else { "right" }, 9.0, t.dim)))
                            .on_click(cx.listener(move |m, _, _, cx| {
                                if open {
                                    m.layout.closed.push(sec.key().into());
                                } else {
                                    m.layout.closed.retain(|c| c != sec.key());
                                }
                                m.build_side();
                                cx.notify();
                            })),
                    )
                    .into_any_element()
            }
            SideRow::Hint(h) => div().h(s(t.side_row)).pl(s(26.0)).flex().items_center().text_color(rgb(t.faint)).text_size(s(t.size_small)).child(div().min_w_0().truncate().child(*h)).into_any_element(),
            SideRow::Favorite(path) => self.favorite_row(path, line(("fav", i), self.favorite.as_ref() == Some(path)), cx).into_any_element(),
            SideRow::Folder(rel) => {
                let Some(r) = self.tree_at.get(rel).and_then(|i| self.tree.get(*i)) else { return div().into_any_element() };
                let name = match (&self.open, rel.is_empty()) {
                    (Some(o), true) => o.project.name.clone(),
                    _ => rel.rsplit('/').next().unwrap_or_default().to_string(),
                };
                let (go, toggle, ask) = (rel.clone(), rel.clone(), rel.clone());
                let name = self.rename_box(files::TREE, rel).map_or_else(|| text(name), |b| b).flex_1().min_w_0();
                let mark = (r.has_children && r.depth > 0).then(|| icon(if r.open { "down" } else { "right" }, 9.0, t.faint));
                line(("tree", i), *rel == self.tabs.cur().p.folder)
                    .pl(s(6.0 + r.depth as f32 * 12.0))
                    .gap(s(4.0))
                    .child(
                        div().id("mark").flex_none().w(s(18.0)).h_full().flex().items_center().justify_center().children(mark).on_mouse_down(
                            MouseButton::Left,
                            cx.listener(move |m, _, _, cx| {
                                cx.stop_propagation();
                                if !m.expanded.remove(&toggle) {
                                    m.expanded.insert(toggle.clone());
                                }
                                m.relist();
                                cx.notify();
                            }),
                        ),
                    )
                    .child(icon("folder", 15.0, t.folder[0]))
                    .child(name)
                    .children(self.zone(rel, cx))
                    .when(self.is_cut(rel), |d| d.opacity(0.5))
                    .on_mouse_down(MouseButton::Left, cx.listener(move |m, _, _, cx| m.go(go.clone(), cx)))
                    .on_mouse_down(MouseButton::Right, cx.listener(move |m, e: &MouseDownEvent, w, cx| {
                        cx.stop_propagation();
                        m.open_context(On::Tree, vec![ask.clone()], e.position, w, cx)
                    }))
                    .into_any_element()
            }
            SideRow::Tag(tag) => {
                let on = self.tabs.cur().filter.tags.contains(tag);
                let name = tag.clone();
                line(("tag", i), on)
                    .pl(s(26.0))
                    .cursor_pointer()
                    .tooltip(tip("クリックでこのタグの付いたものに絞り込み"))
                    .child(icon("tag", 14.0, t.dim))
                    .child(text(tag.clone()).flex_1().min_w_0())
                    .on_mouse_down(MouseButton::Left, cx.listener(move |m, _, _, cx| m.toggle_tag_filter(&name, cx)))
                    .into_any_element()
            }
        }
    }

    fn favorite_row(&self, path: &str, row: Stateful<Div>, cx: &mut Context<Self>) -> Stateful<Div> {
        let t = th();
        let row = row.pl(s(26.0)).pr(s(4.0));
        if self.naming.as_deref() == Some(path) {
            let field = div().flex_1().min_w_0().h(s(20.0)).px(s(4.0)).rounded(px(2.0)).bg(rgb(t.window)).border_1().border_color(rgb(t.accent));
            return row.child(field.child(self.name_input.clone()));
        }
        let label = self.marks.favorites().iter().find(|f| f.path == path).map_or(String::new(), |f| f.label().to_string());
        let e = self.entries.get(path);
        let lost = self.loaded && e.is_none();
        let mark = match e.map(|e| e.kind) {
            Some(Kind::Dir) => icon("folder", 15.0, t.folder[0]),
            _ => icon("file", 14.0, t.dim),
        };
        let full = self.open.as_ref().map_or(String::new(), |o| o.project.display_path(path, self.prefs.full_paths));
        let (open, remove, ask) = (path.to_string(), path.to_string(), path.to_string());
        let zone = e.filter(|e| e.kind == Kind::Dir).and_then(|_| self.zone(path, cx));
        row.group("fav")
            .children(zone)
            .on_mouse_down(MouseButton::Right, cx.listener(move |m, e: &MouseDownEvent, w, cx| {
                cx.stop_propagation();
                m.open_context(On::Favorite, vec![ask.clone()], e.position, w, cx)
            }))
            .tooltip(tip(if lost { format!("見つかりません: {full}") } else { full }))
            .child(mark)
            .child(text(label).flex_1().min_w_0().when(lost, |d| d.text_color(rgb(t.faint))))
            .when(lost, |d| d.child(div().flex_none().text_color(rgb(t.warn)).child("⚠")))
            .child(
                div().id("unfav").flex_none().size(s(24.0)).flex().items_center().justify_center().invisible().group_hover("fav", |x| x.visible())
                    .child(icon("close", 10.0, t.dim))
                    .on_mouse_down(MouseButton::Left, cx.listener(move |m, _, _, cx| {
                        cx.stop_propagation();
                        m.unfavorite(&remove, cx);
                    })),
            )
            .on_mouse_down(MouseButton::Left, cx.listener(move |m, _, w, cx| {
                cx.stop_propagation();
                m.open_favorite(open.clone(), w, cx)
            }))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    // gpui exports a macro of the same name.
    use core::prelude::v1::test;

    #[test]
    fn only_the_difference_is_replaced() {
        let f = |v: &[&str]| v.iter().map(|x| SideRow::Tag(x.to_string())).collect::<Vec<_>>();
        assert_eq!(change(&f(&["a", "b", "c"]), &f(&["a", "x", "y", "c"])), (1..2, 2));
        assert_eq!(change(&f(&["a", "a"]), &f(&["a", "a", "a"])), (2..2, 1));
        assert_eq!(change(&f(&["a", "a", "a"]), &f(&["a"])), (1..3, 0));
        assert_eq!(change(&[], &f(&["a"])), (0..0, 1));
        assert_eq!(change(&f(&["a"]), &f(&["a"])), (1..1, 0));
    }
}
