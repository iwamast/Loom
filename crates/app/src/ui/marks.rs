//! Tags and favourites: what can be done with them, and the tag part of the details panel.
use super::frame::{band, button, icon_button, text, tip};
use super::dialog::{Dialog, Link};
use super::sidebar::SideRow;
use super::*;

/// Tags offered below the input box.
const OFFERED: usize = 14;

impl Main {
    pub(super) fn typing(&self, window: &Window, cx: &App) -> bool {
        [&self.search, &self.tag_input, &self.name_input, &self.rename_input, &self.ue.search].iter().any(|i| i.read(cx).focus.is_focused(window))
    }

    pub(super) fn marked(&mut self, r: anyhow::Result<bool>, cx: &mut Context<Self>) {
        match r {
            Ok(true) => {
                log(|| "marks saved".into());
                self.build_side();
                if self.tabs.tab().panes.iter().any(|v| !v.query.tags.is_empty() || !v.filter.my.is_empty() || places::coll_of(&v.p.folder).is_some()) {
                    self.relist();
                } else if !self.mine.list.is_empty() {
                    self.tabs.views().for_each(|v| v.uncount());
                    (0..self.tabs.tab().panes.len()).for_each(|i| self.count_kinds(i));
                }
                self.count_soon(cx);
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
        let Some(first) = self.tabs.cur().selected.first() else { return };
        if outside(first) {
            self.note = Some("外部フォルダのファイルにはタグを付けられません".into());
            return cx.notify();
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
                let to = self.naming_focus();
                self.finish_naming(window, cx);
                if self.dialogs.is_empty() {
                    window.focus(&to, cx);
                }
            }
            "enter" => self.enter_tags(cx),
            "escape" if naming => {
                let to = self.naming_focus();
                self.naming = None;
                window.focus(&to, cx);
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
        let of = self.linkable(rels);
        if of.is_empty() {
            self.note = Some("お気に入りにできるのは、プロジェクトか、登録した外部フォルダの中のファイルとフォルダだけです".into());
            return cx.notify();
        }
        if of.iter().all(|r| self.marks.is_favorite(r)) {
            let r = self.marks.remove_favorites(&of);
            return self.marked(r, cx);
        }
        self.make_favorites(&of, cx);
    }

    /// Those that can be favourites, or else the folder on screen.
    fn linkable(&self, rels: &[String]) -> Vec<String> {
        let v: Vec<_> = rels.iter().filter(|r| self.can_link(r)).cloned().collect();
        if v.is_empty() { Some(self.tabs.cur().p.folder.clone()).filter(|r| self.can_link(r)).into_iter().collect() } else { v }
    }

    fn make_favorites(&mut self, of: &[String], cx: &mut Context<Self>) {
        // Programs, too: `learn` leaves them out.
        let (of, own): (Vec<_>, _) = (of.iter().filter_map(|r| self.entry(r)).cloned().collect(), of);
        if of.len() < own.len() && self.learn(own, cx, |m, v, cx| m.make_favorites(&v, cx)) {
            return;
        }
        let r = self.marks.set_favorite(&of, true);
        self.marked(r, cx);
    }

    pub(super) fn add_favorite(&mut self, cx: &mut Context<Self>) {
        let of = self.linkable(&self.selection());
        if of.is_empty() {
            self.note = Some("お気に入りに入れるファイルかフォルダを選んでください".into());
            return cx.notify();
        }
        self.make_favorites(&of, cx);
    }

    /// Where the keyboard goes after a name was typed.
    fn naming_focus(&self) -> FocusHandle {
        if matches!(self.naming, Some(SideRow::ShelfTab(_) | SideRow::ShelfItem(..))) { &self.shelf.focus } else { &self.side_focus }.clone()
    }

    pub(super) fn toggle_folder_favorite(&mut self, cx: &mut Context<Self>) {
        let folder = self.tabs.cur().p.folder.clone();
        if self.can_link(&folder) {
            self.toggle_favorite_of(&[folder], cx);
        }
    }

    /// The name of a favourite as it is shown here, or a tag of all files that have it.
    pub(super) fn start_naming(&mut self, row: SideRow, window: &mut Window, cx: &mut Context<Self>) {
        let label = match &row {
            SideRow::Favorite(path) => self.marks.favorites().iter().find(|f| f.path == *path).map(|f| f.label().to_string()),
            SideRow::Tag(t) => Some(t.clone()),
            SideRow::Coll(c) if c.parse::<u64>().is_ok() => Some(self.coll_name(c)).filter(|n| !n.is_empty()),
            SideRow::ShelfTab(i) => self.shelves.tab(*i).map(|t| t.name.clone()),
            SideRow::ShelfItem(i, p) => self.shelves.tab(*i).and_then(|t| t.items.iter().find(|x| x.place.path == *p)).map(|x| self.shelf_label(x)),
            _ => None,
        };
        let Some(label) = label else {
            if let SideRow::Coll(_) = row {
                self.note = Some("最初からあるコレクションの名前は変えられません".into());
                cx.notify();
            }
            return;
        };
        if matches!(row, SideRow::ShelfTab(_) | SideRow::ShelfItem(..)) { self.shelf.at = Some(row.clone()) } else { self.side_at = Some(row.clone()) }
        self.naming = Some(row);
        self.name_input.update(cx, |s, cx| {
            s.set_text(&label, cx);
            s.select_all(cx);
            window.focus(&s.focus, cx);
        });
        cx.notify();
    }

    pub(super) fn finish_naming(&mut self, window: &mut Window, cx: &mut Context<Self>) {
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
            Some(SideRow::Tag(t)) => self.ask_retag(&t, &name, window, cx),
            Some(SideRow::Coll(c)) => {
                let r = self.colls.edit(|x| x.rename(c.parse().ok()?, &name));
                self.kept(r, cx);
            }
            Some(SideRow::ShelfTab(i)) => {
                let r = self.shelves.edit(|x| x.rename_tab(i, &name));
                self.kept(r, cx);
            }
            Some(SideRow::ShelfItem(i, p)) => {
                let r = self.shelves.edit(|x| x.rename(i, &p, &name));
                self.kept(r, cx);
            }
            _ => cx.notify(),
        }
    }

    pub(super) fn unfavorite(&mut self, path: &str, cx: &mut Context<Self>) {
        let r = self.marks.remove_favorites(&[path.into()]);
        if r.as_ref().is_ok_and(|x| *x) {
            self.note = Some("お気に入りから外しました（ファイルはそのままです）".into());
        }
        self.marked(r, cx);
    }

    /// Lets the user show where a favourite or something on the shelf is now.
    pub(super) fn find_lost(&mut self, link: Link, path: String, window: &mut Window, cx: &mut Context<Self>) {
        let file = match link {
            Link::Favorite => self.marks.favorites().iter().any(|f| f.path == path && f.is_file()),
            Link::Shelf(t) => self.shelves.tab(t).is_some_and(|t| t.items.iter().any(|i| i.place.path == path && i.place.is_file())),
        };
        if outside(&path) && clio_catalog::is_program(&path) {
            let hwnd = self.hwnd;
            let job = cx.background_executor().spawn(async move { win::pick_files(hwnd, "新しい場所を選ぶ", Some(win::PROGRAMS)) });
            return cx.spawn_in(window, async move |this, cx| {
                if let Some(p) = job.await.into_iter().next() {
                    let _ = this.update(cx, |m, cx| m.repoint(link, &path, &p, cx));
                }
            })
            .detach();
        }
        let rx = cx.prompt_for_paths(PathPromptOptions { files: file, directories: !file, multiple: false, prompt: Some("新しい場所を選ぶ".into()) });
        cx.spawn_in(window, async move |this, cx| {
            if let Ok(Ok(Some(p))) = rx.await {
                if let Some(p) = p.into_iter().next() {
                    let _ = this.update_in(cx, |m, _, cx| m.repoint(link, &path, &p, cx));
                }
            }
        })
        .detach();
    }

    pub(super) fn repoint(&mut self, link: Link, path: &str, to: &std::path::Path, cx: &mut Context<Self>) {
        let new = self.open.as_ref().map_or(String::new(), |o| o.project.rel(to));
        if let Link::Shelf(t) = link {
            if outside(&new) && clio_catalog::is_program(&new) {
                let r = self.shelves.edit(|x| x.repoint(t, path, clio_catalog::Place::at(&new)));
                self.kept(r, cx);
                return cx.notify();
            }
        }
        if self.can_link(&new) {
            let (path, to) = (path.to_string(), to.to_path_buf());
            if self.learn(&[new.clone()], cx, move |m, _, cx| m.repoint(link, &path, &to, cx)) {
                return;
            }
        }
        let rel = self.open.as_ref().and_then(|o| files::relative(&o.project.root, to));
        let entry = self.entry(&new).filter(|_| self.can_link(&new)).cloned().or_else(|| rel.and_then(|r| self.entries.get(&r).or_else(|| self.entries.values().find(|e| e.rel.to_lowercase() == r.to_lowercase())).cloned()));
        let Some(e) = entry else {
            self.error = Some("指定できるのは、開いているプロジェクトか、登録した外部フォルダの中のものだけです".into());
            return cx.notify();
        };
        match link {
            Link::Favorite => {
                let r = self.marks.repoint_favorite(path, &e);
                if r.is_ok() {
                    self.side_at = Some(SideRow::Favorite(e.rel));
                }
                self.marked(r, cx);
            }
            Link::Shelf(t) => {
                let r = self.shelves.edit(|x| x.repoint(t, path, clio_catalog::Place::of(&e)));
                if self.kept(r, cx).is_some() {
                    self.shelf.at = Some(SideRow::ShelfItem(t, e.rel));
                } else if self.error.is_none() {
                    self.note = Some("このシェルフにもうあります".into());
                }
            }
        }
    }

    pub(super) fn open_favorite(&mut self, path: String, window: &mut Window, cx: &mut Context<Self>) {
        self.side_at = Some(SideRow::Favorite(path.clone()));
        self.open_link(Link::Favorite, path, window, cx);
    }

    /// The thing itself is opened, as if it was in the list.
    pub(super) fn open_link(&mut self, link: Link, path: String, window: &mut Window, cx: &mut Context<Self>) {
        self.menu = Menu::None;
        window.focus(&self.focus, cx);
        let file = match link {
            Link::Favorite => self.marks.favorites().iter().any(|f| f.path == path && f.is_file()),
            Link::Shelf(t) => self.shelves.tab(t).is_some_and(|t| t.items.iter().any(|i| i.place.path == path && i.place.is_file())),
        };
        match self.entry(&path).map(|e| e.kind) {
            _ if path == clio_catalog::ROOT => self.open_place(String::new(), cx),
            _ if self.trouble(&path).is_some() => self.show_dialog(Dialog::Lost { link, path }, window, cx),
            // Not looked at yet.
            None if outside(&path) && (file || clio_catalog::is_program(&path)) => self.open_files(&[path], false, window, cx),
            None if outside(&path) => {
                self.learn(&[path.clone()], cx, move |m, v, cx| if m.external.root_of(&v[0]).is_some() { m.open_place(path, cx) });
            }
            Some(Kind::Dir) => self.open_place(path, cx),
            Some(_) => self.open_files(&[path], false, window, cx),
            None if self.loaded => self.show_dialog(Dialog::Lost { link, path }, window, cx),
            None => {}
        }
        cx.notify();
    }

    /// Favourite button, tags of the selection, and a box to add more.
    pub(super) fn tag_panel(&mut self, cx: &mut Context<Self>) -> Div {
        if self.tabs.cur().selected.iter().any(|r| outside(r)) {
            let star = self.star(&self.tabs.cur().selected.iter().filter(|r| self.can_link(r)).cloned().collect::<Vec<_>>(), cx);
            return div().flex_none().child(band("タグ").mx(s(6.0)).pl(s(12.0)).pr(s(4.0)).child(star)).child(
                div().px(s(12.0)).pt(s(8.0)).quiet(th().dim).text_size(s(th().size_small)).child("外部フォルダのファイルには付けられません"),
            );
        }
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
                    .group(LIT).hover(|x| x.bg(rgb(t.hover))).child(icon("close", 9.0, t.dim))
                    .on_click(cx.listener(move |m, _, _, cx| {
                        let r = m.marks.remove_tag(&m.chosen(), &tag);
                        m.marked(r, cx);
                    })),
            )
        }).collect();
        let offers: Vec<_> = offered.into_iter().enumerate().map(|(i, tag)| {
            button(("offer", i), "").max_w_full().bg(rgb(t.side)).child(text(format!("＋ {tag}")).min_w_0().quiet(t.dim)).on_click(cx.listener(move |m, _, _, cx| {
                m.add_tag(&tag, cx);
                m.tag_input.update(cx, |x, cx| x.set_text("", cx));
            }))
        }).collect();
        let star = self.star(&sel, cx);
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

    fn star(&self, sel: &[String], cx: &mut Context<Self>) -> Stateful<Div> {
        let on = !sel.is_empty() && sel.iter().all(|r| self.marks.is_favorite(r));
        icon_button("favorite", if on { "star-on" } else { "star" }, self.set.keys.hint(if on { "お気に入りから外す" } else { "お気に入りに追加" }, "favorite"), false)
            .on_click(cx.listener(|m, _, _, cx| m.toggle_favorite(cx)))
    }

    /// Small signs in the corner of a tile.
    pub(super) fn badges(&self, e: &Entry) -> Option<Div> {
        let (star, tag) = (self.marks.is_favorite(&e.rel), self.marks.tags(&e.rel).next().is_some());
        (star || tag || e.online).then(|| {
            div().absolute().top(s(4.0)).right(s(4.0)).flex().items_center().gap(s(3.0)).px(s(3.0)).h(s(16.0)).rounded(s(3.0)).bg(rgba(0x000000a0))
                .when(e.online, |d| d.child(icon("cloud", 11.0, th().item)))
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

    /// Keeps tags, favourites, lists and the open folder on things that were moved or renamed.
    pub(super) fn follow(&mut self, moved: &[(String, String)], fresh: &[Entry]) {
        let t = std::time::Instant::now();
        let trail = Trail::new(moved, fresh, &self.entries);
        for r in [self.marks.follow(&trail), self.shelves.follow(&trail), self.colls.follow(&trail), self.spaces.follow(&trail), self.opened.follow(&trail), self.folders.follow(&trail)] {
            match r {
                Ok(true) => log(|| format!("marks followed in {:.0} ms", t.elapsed().as_secs_f64() * 1e3)),
                Ok(false) => {}
                Err(e) => self.error = Some(format!("{e:#}")),
            }
        }
        let all = &self.entries;
        self.tabs.follow(moved, |r| r.is_empty() || all.contains_key(r) || outside(r) || places::coll_of(r).is_some());
        for (a, b) in moved {
            if self.expanded.remove(a) {
                self.expanded.insert(b.clone());
            }
            if let Some(SideRow::Favorite(p)) = self.side_at.as_mut().filter(|r| **r == SideRow::Favorite(a.clone())) {
                *p = b.clone();
            }
            if let Some(SideRow::ShelfItem(_, p)) = self.shelf.at.as_mut().filter(|r| matches!(r, SideRow::ShelfItem(_, p) if p == a)) {
                *p = b.clone();
            }
        }
    }
}
