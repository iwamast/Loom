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
        let list = self.open.is_some().then(|| list(self.side_list.clone(), cx.processor(|m, i, w, cx| m.side_row(i, w, cx))).size_full().pb(s(8.0)));
        // The keyboard belongs to the side bar only after a click on a favourite or a tag: folders leave it to the files.
        div().flex_none().w(s(width)).h_full().child(div().absolute().size_0().track_focus(&self.side_focus)).py(s(4.0)).bg(rgb(t.side)).rounded(s(t.r_panel)).overflow_hidden().text_size(s(t.size_list)).children(list)
    }

    /// Rows of the same section, for the arrow keys.
    fn siblings(&self, of: &SideRow) -> Vec<SideRow> {
        self.side.iter().filter(|r| std::mem::discriminant(*r) == std::mem::discriminant(of)).cloned().collect()
    }

    fn side_select(&mut self, row: SideRow, cx: &mut Context<Self>) {
        if let Some(i) = self.side.iter().position(|r| *r == row) {
            self.side_list.scroll_to_reveal_item(i);
        }
        self.side_at = Some(row);
        cx.notify();
    }

    /// The keyboard goes to the favourites, or to the tags if there are none.
    pub(super) fn enter_side(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let ok = |r: &&SideRow| matches!(r, SideRow::Favorite(_) | SideRow::Tag(_));
        let row = self.side.iter().filter(ok).find(|r| self.side_at.as_ref() == Some(*r)).or_else(|| self.side.iter().find(ok)).cloned();
        if let Some(r) = row {
            window.focus(&self.side_focus, cx);
            self.side_select(r, cx);
        }
    }

    /// Keys while a favourite or a tag is selected in the side bar. False: not meant for it.
    pub(super) fn side_key(&mut self, e: &KeyDownEvent, window: &mut Window, cx: &mut Context<Self>) -> bool {
        let (k, m) = (e.keystroke.key.as_str(), &e.keystroke.modifiers);
        if m.control && ["z", "y", "w"].contains(&k) || m.alt && ["left", "right"].contains(&k) {
            return false;
        }
        cx.stop_propagation();
        let plain = !m.control && !m.alt && !m.shift;
        let row = self.side_at.clone().filter(|r| self.side.contains(r));
        let (Some(row), false) = (row, k == "escape" || k == "tab") else {
            window.focus(&self.focus, cx);
            cx.notify();
            return true;
        };
        let near = self.siblings(&row);
        let at = near.iter().position(|r| *r == row).unwrap();
        match (k, &row) {
            ("up", SideRow::Favorite(p)) if m.alt && at > 0 => self.move_favorite(p, at - 1, cx),
            ("down", SideRow::Favorite(p)) if m.alt => self.move_favorite(p, at + 2, cx),
            ("up", _) if plain && at > 0 => self.side_select(near[at - 1].clone(), cx),
            ("down", _) if plain && at + 1 < near.len() => self.side_select(near[at + 1].clone(), cx),
            ("enter", SideRow::Favorite(p)) => self.open_favorite(p.clone(), window, cx),
            ("enter" | "space", SideRow::Tag(t)) => self.toggle_tag_filter(t, cx),
            ("f2", _) => self.start_naming(row, window, cx),
            ("delete", SideRow::Favorite(p)) if plain => {
                self.unfavorite(p, cx);
                match near.get(at + 1).or(at.checked_sub(1).map(|i| &near[i])) {
                    Some(n) => self.side_select(n.clone(), cx),
                    // Nothing left here: the next Delete must not hit the files unseen, so none of them stays selected.
                    None => self.side_at = None,
                }
            }
            ("menu", _) => self.side_context(&row, window, cx),
            ("f10", _) if m.shift => self.side_context(&row, window, cx),
            _ => {}
        }
        true
    }

    fn side_context(&mut self, row: &SideRow, window: &mut Window, cx: &mut Context<Self>) {
        let Some(b) = self.side.iter().position(|r| r == row).and_then(|i| self.side_list.bounds_for_item(i)) else { return };
        match row {
            SideRow::Favorite(p) => self.open_context(On::Favorite, vec![p.clone()], b.center(), window, cx),
            SideRow::Tag(t) => self.open_context(On::Tag, vec![t.clone()], b.center(), window, cx),
            _ => {}
        }
    }

    fn move_favorite(&mut self, path: &str, to: usize, cx: &mut Context<Self>) {
        let r = self.marks.move_favorite(path, to);
        self.marked(r, cx);
        self.side_select(SideRow::Favorite(path.into()), cx);
    }

    /// While a favourite is dragged: where it would go.
    pub(super) fn drag_favorite(&mut self, y: Pixels, cx: &mut Context<Self>) {
        let rows = self.side.iter().enumerate().filter(|(_, r)| matches!(r, SideRow::Favorite(_)));
        self.fav_to = rows.enumerate().find(|(_, (i, _))| self.side_list.bounds_for_item(*i).is_some_and(|b| y < b.center().y)).map(|(n, _)| n).or(Some(usize::MAX));
        cx.notify();
    }

    pub(super) fn drop_favorite(&mut self, cx: &mut Context<Self>) {
        if let (Some(to), Some(SideRow::Favorite(p))) = (self.fav_to.take(), self.side_at.clone()) {
            self.move_favorite(&p, to, cx);
        }
    }

    fn side_row(&self, i: usize, window: &Window, cx: &mut Context<Self>) -> AnyElement {
        let t = th();
        let here = self.side_focus.is_focused(window);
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
            SideRow::Favorite(path) => self.favorite_row(path, line(("fav", i), here && self.side_at.as_ref() == Some(&self.side[i])), i, here, cx).into_any_element(),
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
                let row = line(("tag", i), on).pl(s(26.0));
                if self.naming.as_ref() == Some(&self.side[i]) {
                    return row.pr(s(4.0)).child(self.name_box()).into_any_element();
                }
                let (name, ask) = (tag.clone(), tag.clone());
                row
                    .border_1()
                    .border_color(if here && self.side_at.as_ref() == Some(&self.side[i]) { rgb(t.focus) } else { rgba(0) })
                    .cursor_pointer()
                    .tooltip(tip("クリックでこのタグの付いたものに絞り込み　F2 で名前を変更・統合"))
                    .child(icon("tag", 14.0, t.dim))
                    .child(text(tag.clone()).flex_1().min_w_0())
                    .on_mouse_down(MouseButton::Left, cx.listener(move |m, _, w, cx| {
                        cx.stop_propagation();
                        w.focus(&m.side_focus, cx);
                        m.side_at = Some(SideRow::Tag(name.clone()));
                        m.toggle_tag_filter(&name, cx)
                    }))
                    .on_mouse_down(MouseButton::Right, cx.listener(move |m, e: &MouseDownEvent, w, cx| {
                        cx.stop_propagation();
                        m.open_context(On::Tag, vec![ask.clone()], e.position, w, cx)
                    }))
                    .into_any_element()
            }
        }
    }

    fn name_box(&self) -> Div {
        let t = th();
        div().flex_1().min_w_0().h(s(20.0)).px(s(4.0)).rounded(px(2.0)).bg(rgb(t.window)).border_1().border_color(rgb(t.accent)).child(self.name_input.clone())
    }

    fn favorite_row(&self, path: &str, row: Stateful<Div>, i: usize, here: bool, cx: &mut Context<Self>) -> Stateful<Div> {
        let t = th();
        let row = row.pl(s(26.0)).pr(s(4.0));
        if self.naming.as_ref() == Some(&self.side[i]) {
            return row.child(self.name_box());
        }
        let on = self.side_at.as_ref() == Some(&self.side[i]);
        // A line where the dragged one would go.
        let last = !matches!(self.side.get(i + 1), Some(SideRow::Favorite(_)));
        let gap = self.fav_to.and_then(|n| {
            let mark = div().absolute().left(s(8.0)).right(s(8.0)).h(px(2.0)).bg(rgb(t.focus));
            // The favourites come right after their heading, the first row.
            if n == i - 1 { Some(mark.top_0()) } else if n == usize::MAX && last { Some(mark.bottom_0()) } else { None }
        });
        let row = row.children(gap).border_1().border_color(if on && here { rgb(t.focus) } else { rgba(0) }).when(on && !here, |d| d.bg(rgb(t.raised)));
        let label = self.marks.favorites().iter().find(|f| f.path == path).map_or(String::new(), |f| f.label().to_string());
        let e = self.entries.get(path);
        let lost = self.loaded && e.is_none();
        let mark = match e.map(|e| e.kind) {
            Some(Kind::Dir) => icon("folder", 15.0, t.folder[0]),
            _ => icon("file", 14.0, t.dim),
        };
        let full = self.open.as_ref().map_or(String::new(), |o| o.project.display_path(path, self.prefs.full_paths));
        let (this, remove, ask) = (path.to_string(), path.to_string(), path.to_string());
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
            .on_mouse_down(MouseButton::Left, cx.listener(move |m, e: &MouseDownEvent, w, cx| {
                cx.stop_propagation();
                if e.click_count == 2 {
                    return m.open_favorite(this.clone(), w, cx);
                }
                w.focus(&m.side_focus, cx);
                m.side_at = Some(SideRow::Favorite(this.clone()));
                m.side_press = Some(e.position);
                cx.notify();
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
