//! Tags in the details panel, and the favourites above the folder tree.
use super::*;
use clio_catalog::Marks;

const CHIP: u32 = 0x33475a;
const STAR: u32 = 0xd0b060;
/// Tags offered below the input box.
const OFFERED: usize = 14;

impl Main {
    pub(super) fn typing(&self, window: &Window, cx: &App) -> bool {
        [&self.search, &self.tag_input, &self.name_input].iter().any(|i| i.read(cx).focus.is_focused(window))
    }

    fn marked(&mut self, r: anyhow::Result<bool>, cx: &mut Context<Self>) {
        match r {
            Ok(true) => {
                log(|| "marks saved".into());
                if !self.filter.tags.is_empty() {
                    self.relist();
                }
            }
            Ok(false) => {}
            Err(e) => self.error = Some(format!("{e:#}")),
        }
        cx.notify();
    }

    fn chosen(&self) -> Vec<Entry> {
        self.selected.iter().filter_map(|r| self.entries.get(r)).cloned().collect()
    }

    fn add_tag(&mut self, tag: &str, cx: &mut Context<Self>) {
        let t = std::time::Instant::now();
        let r = self.marks.add_tag(&self.chosen(), tag);
        log(|| format!("tagging {} took {:.0} ms", self.selected.len(), t.elapsed().as_secs_f64() * 1e3));
        self.marked(r, cx);
    }

    /// Adds every comma-separated tag in the box.
    fn enter_tags(&mut self, cx: &mut Context<Self>) {
        let t = self.tag_input.read(cx).text().to_string();
        for tag in t.split([',', '、', '，']) {
            self.add_tag(tag, cx);
        }
        self.tag_input.update(cx, |s, cx| s.set_text("", cx));
    }

    pub(super) fn focus_tags(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.selected.is_empty() {
            return;
        }
        self.prefs.details_open = true;
        self.tag_input.update(cx, |s, cx| window.focus(&s.focus, cx));
        cx.notify();
    }

    /// Keys while typing a tag or the name of a favourite.
    pub(super) fn marks_key(&mut self, e: &KeyDownEvent, window: &mut Window, cx: &mut Context<Self>) {
        let naming = self.name_input.read(cx).focus.is_focused(window);
        let input = if naming { &self.name_input } else { &self.tag_input }.clone();
        if input.read(cx).composing() {
            return;
        }
        match e.keystroke.key.as_str() {
            "enter" if naming => window.focus(&self.focus, cx), // losing the focus saves the name
            "enter" => self.enter_tags(cx),
            "escape" if naming => {
                self.naming = None;
                window.focus(&self.focus, cx);
            }
            "escape" if !input.read(cx).text().is_empty() => input.update(cx, |s, cx| s.set_text("", cx)),
            "escape" => window.focus(&self.focus, cx),
            _ => return,
        }
        cx.notify();
        cx.stop_propagation();
    }

    /// Adds the selection (or the open folder) to the favourites; takes it out when all of it is in.
    pub(super) fn toggle_favorite(&mut self, cx: &mut Context<Self>) {
        let mut of = self.chosen();
        if of.is_empty() {
            of.extend(self.entries.get(&self.prefs.folder).cloned());
        }
        let on = !of.iter().all(|e| self.marks.is_favorite(&e.rel));
        let r = self.marks.set_favorite(&of, on);
        self.marked(r, cx);
    }

    fn toggle_folder_favorite(&mut self, cx: &mut Context<Self>) {
        let Some(e) = self.entries.get(&self.prefs.folder).cloned() else { return };
        let on = !self.marks.is_favorite(&e.rel);
        let r = self.marks.set_favorite(&[e], on);
        self.marked(r, cx);
    }

    /// F2: the favourite clicked last, or else the selected item, or the open folder.
    pub(super) fn start_naming(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let one = self.selected.first().filter(|_| self.selected.len() == 1);
        let Some(path) = [self.favorite.as_ref(), one, Some(&self.prefs.folder)].into_iter().flatten().find(|p| self.marks.is_favorite(p)).cloned() else {
            self.note = Some("F2 は、お気に入りの表示名を変えるキーです（ファイル名は変わりません）".into());
            return cx.notify();
        };
        let label = self.marks.favorites().iter().find(|f| f.path == path).map_or(String::new(), |f| f.label().to_string());
        self.naming = Some(path);
        self.name_input.update(cx, |s, cx| {
            s.set_text(&label, cx);
            s.select_all(cx);
            window.focus(&s.focus, cx);
        });
        cx.notify();
    }

    pub(super) fn finish_naming(&mut self, cx: &mut Context<Self>) {
        if let Some(p) = self.naming.take() {
            let name = self.name_input.read(cx).text().to_string();
            let r = self.marks.rename_favorite(&p, &name);
            self.marked(r, cx);
        }
    }

    fn open_favorite(&mut self, path: String, window: &mut Window, cx: &mut Context<Self>) {
        self.menu = Menu::None;
        window.focus(&self.focus, cx);
        match self.entries.get(&path).map(|e| e.kind) {
            Some(Kind::Dir) => {
                self.clear_filter(cx);
                self.go(path.clone(), cx);
            }
            Some(_) => self.show_in_folder(path.clone(), window, cx),
            None => self.note = Some(format!("見つかりません: /{path}")),
        }
        self.favorite = Some(path);
        cx.notify();
    }

    pub(super) fn star_button(&self, cx: &mut Context<Self>) -> Stateful<Div> {
        let on = self.marks.is_favorite(&self.prefs.folder);
        button("star", if on { "★" } else { "☆" })
            .when(on, |b| b.text_color(rgb(STAR)))
            .when(self.prefs.folder.is_empty(), |b| b.invisible())
            .on_click(cx.listener(|m, _, _, cx| m.toggle_folder_favorite(cx)))
    }

    pub(super) fn favorites_panel(&self, cx: &mut Context<Self>) -> Stateful<Div> {
        let rows: Vec<_> = self.marks.favorites().iter().enumerate().map(|(i, f)| {
            let e = self.entries.get(&f.path);
            let (path, gone) = (f.path.clone(), f.path.clone());
            let row = div()
                .id(("fav", i))
                .group("fav")
                .w_full()
                .h(px(22.0))
                .flex_none()
                .flex()
                .items_center()
                .gap(px(6.0))
                .px(px(8.0));
            if self.naming.as_ref() == Some(&f.path) {
                return row.child(div().flex_1().min_w_0().h(px(20.0)).px(px(4.0)).bg(rgb(BG)).border_1().border_color(rgb(CHIP)).child(self.name_input.clone()));
            }
            let mark = match e.map(|e| e.kind) {
                Some(Kind::Dir) => div().w(px(11.0)).h(px(8.0)).rounded(px(1.0)).bg(rgb(0x857b66)),
                _ => div().w(px(8.0)).h(px(10.0)).mx(px(1.5)).rounded(px(1.0)).bg(rgb(0x6a7885)),
            };
            row.hover(|s| s.bg(rgb(HOVER)))
                .when(self.favorite.as_ref() == Some(&f.path), |d| d.bg(rgb(0x303030)))
                .child(mark.flex_none())
                .child(text(f.label().to_string()).flex_1().min_w_0().when(self.loaded && e.is_none(), |t| t.text_color(rgb(0x6a6a6a)).line_through()))
                .child(
                    div().id(("unfav", i)).flex_none().px(px(4.0)).text_color(rgb(DIM)).invisible().group_hover("fav", |s| s.visible()).child("×").on_mouse_down(
                        MouseButton::Left,
                        cx.listener(move |m, _, _, cx| {
                            cx.stop_propagation();
                            let r = m.marks.remove_favorite(&gone);
                            m.marked(r, cx);
                        }),
                    ),
                )
                .on_mouse_down(MouseButton::Left, cx.listener(move |m, _, w, cx| {
                    cx.stop_propagation();
                    m.open_favorite(path.clone(), w, cx)
                }))
        }).collect();
        let empty = rows.is_empty();
        div()
            .id("favorites")
            .flex_none()
            .max_h(px(240.0))
            .overflow_y_scroll()
            .flex()
            .flex_col()
            .pb(px(6.0))
            .border_b_1()
            .border_color(rgb(LINE))
            .child(div().flex_none().px(px(8.0)).py(px(4.0)).text_color(rgb(DIM)).text_size(px(11.0)).child("お気に入り"))
            .when(empty, |d| d.child(div().px(px(8.0)).text_color(rgb(0x6a6a6a)).text_size(px(11.0)).child("フォルダやファイルを選んで Ctrl+D")))
            .children(rows)
    }

    /// Favourite button, tags of the selection, and a box to add more.
    pub(super) fn tag_panel(&mut self, cx: &mut Context<Self>) -> Div {
        let sel: Vec<String> = self.selected.iter().filter(|r| self.entries.contains_key(*r)).cloned().collect();
        let mut have: std::collections::BTreeMap<String, usize> = Default::default();
        for t in sel.iter().flat_map(|r| self.marks.tags(r)) {
            *have.entry(t.to_string()).or_default() += 1;
        }
        let typed = self.tag_input.read(cx).text().trim().to_lowercase();
        let offered: Vec<String> = self.marks.all_tags().iter()
            .filter(|t| have.get(*t) != Some(&sel.len()) && t.to_lowercase().contains(&typed))
            .take(OFFERED).cloned().collect();
        let chips: Vec<_> = have.into_iter().enumerate().map(|(i, (t, n))| {
            let label = if n == sel.len() { t.clone() } else { format!("{t}（{n}/{}）", sel.len()) };
            div().flex().items_center().max_w_full().gap(px(5.0)).px(px(7.0)).py(px(1.0)).rounded(px(3.0)).bg(rgb(CHIP)).child(text(label).min_w_0()).child(
                div().id(("untag", i)).flex_none().cursor_pointer().text_color(rgb(DIM)).hover(|s| s.text_color(rgb(0xffffff))).child("×").on_click(cx.listener(
                    move |m, _, _, cx| {
                        let r = m.marks.remove_tag(&m.chosen(), &t);
                        m.marked(r, cx);
                    },
                )),
            )
        }).collect();
        let offers: Vec<_> = offered.into_iter().enumerate().map(|(i, t)| {
            button(("offer", i), format!("+ {t}")).max_w_full().truncate().text_size(px(11.0)).on_click(cx.listener(move |m, _, _, cx| {
                m.add_tag(&t, cx);
                m.tag_input.update(cx, |s, cx| s.set_text("", cx));
            }))
        }).collect();
        let on = !sel.is_empty() && sel.iter().all(|r| self.marks.is_favorite(r));
        let favorite = button("favorite", if on { "★ お気に入りから外す" } else { "☆ お気に入りに追加" }).on_click(cx.listener(|m, _, _, cx| m.toggle_favorite(cx)));
        div()
            .flex()
            .flex_col()
            .gap(px(6.0))
            .py(px(6.0))
            .border_t_1()
            .border_b_1()
            .border_color(rgb(0x333333))
            .child(div().text_color(rgb(DIM)).child("タグ"))
            .when(!chips.is_empty(), |d| d.child(div().flex().flex_wrap().gap(px(5.0)).children(chips)))
            .child(div().h(px(22.0)).px(px(6.0)).rounded(px(3.0)).bg(rgb(BG)).border_1().border_color(rgb(0x444444)).child(self.tag_input.clone()))
            .when(!offers.is_empty(), |d| d.child(div().flex().flex_wrap().gap(px(5.0)).children(offers)))
            .child(div().flex().child(favorite))
    }

    /// Small signs in the corner of a tile.
    pub(super) fn badges(&self, rel: &str) -> Option<Div> {
        let (star, tag) = (self.marks.is_favorite(rel), self.marks.tags(rel).next().is_some());
        (star || tag).then(|| {
            div().absolute().top(px(5.0)).right(px(5.0)).flex().items_center().gap(px(3.0)).px(px(3.0)).h(px(14.0)).rounded(px(3.0)).bg(rgba(0x000000a0))
                .when(tag, |d| d.child(div().size(px(7.0)).rounded(px(4.0)).bg(rgb(0x6fa3d0))))
                .when(star, |d| d.child(div().text_size(px(10.0)).text_color(rgb(STAR)).child("★")))
        })
    }

    pub(super) fn load_marks(&mut self, project: &Project) {
        let (m, note) = Marks::load(project);
        (self.marks, self.naming, self.favorite) = (m, None, None);
        if note.is_some() {
            self.error = note;
        }
    }

    /// Keeps tags, favourites and the open folder on things that were moved or renamed.
    pub(super) fn follow(&mut self, moved: &[(String, String)], fresh: &[Entry]) {
        let t = std::time::Instant::now();
        match self.marks.follow(moved, fresh, &self.entries) {
            Ok(true) => log(|| format!("marks followed in {:.0} ms", t.elapsed().as_secs_f64() * 1e3)),
            Ok(false) => {}
            Err(e) => self.error = Some(format!("{e:#}")),
        }
        for (a, b) in moved {
            if *a == self.prefs.folder && !self.entries.contains_key(a) {
                self.prefs.folder = b.clone();
            }
            if self.expanded.remove(a) {
                self.expanded.insert(b.clone());
            }
            if self.favorite.as_ref() == Some(a) {
                self.favorite = Some(b.clone());
            }
        }
    }
}
