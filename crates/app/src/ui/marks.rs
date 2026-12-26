//! Tags and favourites: what can be done with them, and the tag part of the details panel.
use super::frame::{band, button, icon_button, text, tip};
use super::dialog::Dialog;
use super::sidebar::SideRow;
use super::*;

/// Tags offered below the input box.
const OFFERED: usize = 14;

impl Main {
    pub(super) fn typing(&self, window: &Window, cx: &App) -> bool {
        [&self.search, &self.tag_input, &self.name_input, &self.rename_input].iter().any(|i| i.read(cx).focus.is_focused(window))
    }

    pub(super) fn marked(&mut self, r: anyhow::Result<bool>, cx: &mut Context<Self>) {
        match r {
            Ok(true) => {
                log(|| "marks saved".into());
                self.build_side();
                if self.tabs.tab().panes.iter().any(|v| !v.filter.tags.is_empty()) {
                    self.relist();
                }
            }
            Ok(false) => {}
            Err(e) => self.error = Some(format!("{e:#}")),
        }
        cx.notify();
    }

    fn chosen(&self) -> Vec<Entry> {
        self.entries_of(&self.selection())
    }

    fn entries_of(&self, rels: &[String]) -> Vec<Entry> {
        rels.iter().filter_map(|r| self.entries.get(r)).cloned().collect()
    }

    fn add_tag(&mut self, tag: &str, cx: &mut Context<Self>) {
        let t = std::time::Instant::now();
        let r = self.marks.add_tag(&self.chosen(), tag);
        log(|| format!("tagging {} took {:.0} ms", self.tabs.cur().selected.len(), t.elapsed().as_secs_f64() * 1e3));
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
        if self.tabs.cur().selected.is_empty() {
            return;
        }
        self.layout.details_open = true;
        self.tag_input.update(cx, |s, cx| window.focus(&s.focus, cx));
        cx.notify();
    }

    /// Keys while typing a tag or the name of a favourite.
    pub(super) fn marks_key(&mut self, e: &KeyDownEvent, window: &mut Window, cx: &mut Context<Self>) {
        if self.rename_input.read(cx).focus.is_focused(window) {
            if self.rename_input.read(cx).composing() {
                return;
            }
            match e.keystroke.key.as_str() {
                "enter" if !self.finish_rename(true, cx) => {}
                "enter" => window.focus(&self.focus, cx),
                "escape" => {
                    self.files.renaming = None;
                    window.focus(&self.focus, cx);
                }
                _ => return,
            }
            cx.notify();
            return cx.stop_propagation();
        }
        let naming = self.name_input.read(cx).focus.is_focused(window);
        let input = if naming { &self.name_input } else { &self.tag_input }.clone();
        if input.read(cx).composing() {
            return;
        }
        match e.keystroke.key.as_str() {
            "enter" if naming => {
                self.finish_naming(cx);
                window.focus(&self.side_focus, cx);
            }
            "enter" => self.enter_tags(cx),
            "escape" if naming => {
                self.naming = None;
                window.focus(&self.side_focus, cx);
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
        self.toggle_favorite_of(&self.selection(), cx);
    }

    pub(super) fn toggle_favorite_of(&mut self, rels: &[String], cx: &mut Context<Self>) {
        let mut of = self.entries_of(rels);
        if of.is_empty() {
            of.extend(self.entries.get(&self.tabs.cur().p.folder).cloned());
        }
        let on = !of.iter().all(|e| self.marks.is_favorite(&e.rel));
        let r = self.marks.set_favorite(&of, on);
        self.marked(r, cx);
    }

    pub(super) fn toggle_folder_favorite(&mut self, cx: &mut Context<Self>) {
        let Some(e) = self.entries.get(&self.tabs.cur().p.folder).cloned() else { return };
        let on = !self.marks.is_favorite(&e.rel);
        let r = self.marks.set_favorite(&[e], on);
        self.marked(r, cx);
    }

    /// The name of a favourite as it is shown here, or a tag of all files that have it.
    pub(super) fn start_naming(&mut self, row: SideRow, window: &mut Window, cx: &mut Context<Self>) {
        let label = match &row {
            SideRow::Favorite(path) => self.marks.favorites().iter().find(|f| f.path == *path).map(|f| f.label().to_string()),
            SideRow::Tag(t) => Some(t.clone()),
            _ => None,
        };
        let Some(label) = label else { return };
        self.side_at = Some(row.clone());
        self.naming = Some(row);
        self.name_input.update(cx, |s, cx| {
            s.set_text(&label, cx);
            s.select_all(cx);
            window.focus(&s.focus, cx);
        });
        cx.notify();
    }

    pub(super) fn finish_naming(&mut self, cx: &mut Context<Self>) {
        let name = self.name_input.read(cx).text().to_string();
        match self.naming.take() {
            Some(SideRow::Favorite(p)) => {
                let r = self.marks.rename_favorite(&p, &name);
                self.marked(r, cx);
            }
            Some(SideRow::Tag(_)) if name.contains([',', '、', '，']) => {
                self.error = Some("タグの名前に「,」「、」は使えません".into());
                cx.notify();
            }
            Some(SideRow::Tag(t)) => self.retag(&t, &name, false, cx),
            _ => cx.notify(),
        }
    }

    pub(super) fn unfavorite(&mut self, path: &str, cx: &mut Context<Self>) {
        let r = self.marks.remove_favorite(path);
        if r.as_ref().is_ok_and(|x| *x) {
            self.note = Some("お気に入りから外しました（ファイルはそのままです）".into());
        }
        self.marked(r, cx);
    }

    /// Lets the user show where a favourite is now.
    pub(super) fn find_favorite(&mut self, path: String, window: &mut Window, cx: &mut Context<Self>) {
        let file = self.marks.favorites().iter().any(|f| f.path == path && f.is_file());
        let rx = cx.prompt_for_paths(PathPromptOptions { files: file, directories: !file, multiple: false, prompt: Some("お気に入りの新しい場所を選ぶ".into()) });
        cx.spawn_in(window, async move |this, cx| {
            if let Ok(Ok(Some(p))) = rx.await {
                if let Some(p) = p.into_iter().next() {
                    let _ = this.update_in(cx, |m, _, cx| m.repoint(&path, &p, cx));
                }
            }
        })
        .detach();
    }

    pub(super) fn repoint(&mut self, path: &str, to: &std::path::Path, cx: &mut Context<Self>) {
        let rel = self.open.as_ref().and_then(|o| files::relative(&o.project.root, to));
        let entry = rel.and_then(|r| self.entries.get(&r).or_else(|| self.entries.values().find(|e| e.rel.to_lowercase() == r.to_lowercase())).cloned());
        let Some(e) = entry else {
            self.error = Some("お気に入りにできるのは、開いているプロジェクトの中のものだけです".into());
            return cx.notify();
        };
        let r = self.marks.repoint_favorite(path, &e);
        if r.is_ok() {
            self.side_at = Some(SideRow::Favorite(e.rel));
        }
        self.marked(r, cx);
    }

    pub(super) fn open_favorite(&mut self, path: String, window: &mut Window, cx: &mut Context<Self>) {
        self.menu = Menu::None;
        window.focus(&self.focus, cx);
        match self.entries.get(&path).map(|e| e.kind) {
            Some(Kind::Dir) => {
                self.clear_filter(cx);
                self.go(path.clone(), cx);
            }
            Some(_) => self.show_in_folder(path.clone(), window, cx),
            None if self.loaded => self.show_dialog(Dialog::Lost { path: path.clone() }, window, cx),
            None => {}
        }
        self.side_at = Some(SideRow::Favorite(path));
        cx.notify();
    }

    /// Favourite button, tags of the selection, and a box to add more.
    pub(super) fn tag_panel(&mut self, cx: &mut Context<Self>) -> Div {
        let sel: Vec<String> = self.tabs.cur().selected.iter().filter(|r| self.entries.contains_key(*r)).cloned().collect();
        let mut have: std::collections::BTreeMap<String, usize> = Default::default();
        for t in sel.iter().flat_map(|r| self.marks.tags(r)) {
            *have.entry(t.to_string()).or_default() += 1;
        }
        let typed = self.tag_input.read(cx).text().trim().to_lowercase();
        let offered: Vec<String> = self.marks.all_tags().iter()
            .filter(|t| have.get(*t) != Some(&sel.len()) && t.to_lowercase().contains(&typed))
            .take(OFFERED).cloned().collect();
        let t = th();
        let chips: Vec<_> = have.into_iter().enumerate().map(|(i, (tag, n))| {
            let label = if n == sel.len() { tag.clone() } else { format!("{tag}（{n}/{}）", sel.len()) };
            div().flex().items_center().max_w_full().h(s(24.0)).pl(s(8.0)).rounded(px(2.0)).bg(rgb(t.thumb)).child(text(label).min_w_0()).child(
                div().id(("untag", i)).flex_none().size(s(22.0)).flex().items_center().justify_center().cursor_pointer().tooltip(tip("このタグを外す"))
                    .hover(|x| x.bg(rgb(t.hover))).child(icon("close", 9.0, t.dim))
                    .on_click(cx.listener(move |m, _, _, cx| {
                        let r = m.marks.remove_tag(&m.chosen(), &tag);
                        m.marked(r, cx);
                    })),
            )
        }).collect();
        let offers: Vec<_> = offered.into_iter().enumerate().map(|(i, tag)| {
            button(("offer", i), format!("＋ {tag}")).max_w_full().bg(rgb(t.side)).text_color(rgb(t.dim)).on_click(cx.listener(move |m, _, _, cx| {
                m.add_tag(&tag, cx);
                m.tag_input.update(cx, |x, cx| x.set_text("", cx));
            }))
        }).collect();
        let on = !sel.is_empty() && sel.iter().all(|r| self.marks.is_favorite(r));
        let star = icon_button("favorite", if on { "star-on" } else { "star" }, if on { "お気に入りから外す（Ctrl+D）" } else { "お気に入りに追加（Ctrl+D）" }, false)
            .on_click(cx.listener(|m, _, _, cx| m.toggle_favorite(cx)));
        div()
            .flex_none()
            .child(band("タグ").mx(s(6.0)).pl(s(12.0)).pr(s(4.0)).child(star))
            .child(
                div().flex().flex_col().gap(s(6.0)).px(s(12.0)).pt(s(8.0))
                    .when(!chips.is_empty(), |d| d.child(div().flex().flex_wrap().gap(s(4.0)).children(chips)))
                    .child(div().h(s(24.0)).px(s(6.0)).rounded(s(t.r_button)).bg(rgb(t.field)).border_1().border_color(rgb(t.raised_edge)).child(self.tag_input.clone()))
                    .when(!offers.is_empty(), |d| d.child(div().flex().flex_wrap().gap(s(4.0)).children(offers))),
            )
    }

    /// Small signs in the corner of a tile.
    pub(super) fn badges(&self, rel: &str) -> Option<Div> {
        let (star, tag) = (self.marks.is_favorite(rel), self.marks.tags(rel).next().is_some());
        (star || tag).then(|| {
            div().absolute().top(s(4.0)).right(s(4.0)).flex().items_center().gap(s(3.0)).px(s(3.0)).h(s(16.0)).rounded(s(3.0)).bg(rgba(0x000000a0))
                .when(tag, |d| d.child(icon("tag", 10.0, th().item)))
                .when(star, |d| d.child(icon("star-on", 10.0, th().warn)))
        })
    }

    pub(super) fn load_marks(&mut self, project: &Project) {
        let (m, note) = Marks::load(project);
        (self.marks, self.naming, self.side_at) = (m, None, None);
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
        let all = &self.entries;
        self.tabs.follow(moved, |r| r.is_empty() || all.contains_key(r));
        for (a, b) in moved {
            if self.expanded.remove(a) {
                self.expanded.insert(b.clone());
            }
            if let Some(SideRow::Favorite(p)) = self.side_at.as_mut().filter(|r| **r == SideRow::Favorite(a.clone())) {
                *p = b.clone();
            }
        }
    }
}
