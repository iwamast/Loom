//! The context menu: what it shows for what was clicked, and what its commands do.
use super::dialog::Dialog;
use super::frame::text;
use super::sidebar::SideRow;
use super::*;
use crate::menu::{LINE, shown};
use clio_files::archive::is_archive;

/// What was clicked.
#[derive(Clone, Copy, PartialEq, Debug)]
pub(super) enum On {
    Items,
    Blank,
    Tree,
    Favorite,
    /// The path of a pane.
    Path,
    /// A tag in the side bar.
    Tag,
}

struct Row {
    /// `-` for a line.
    id: String,
    name: String,
    key: &'static str,
    /// It cannot be used now.
    off: bool,
    /// Switched on or off; none for commands.
    tick: Option<bool>,
}

pub(super) struct ContextMenu {
    at: Point<Pixels>,
    on: On,
    rels: Vec<String>,
    folder: String,
    rows: Vec<Row>,
    hot: Option<usize>,
}

impl Main {
    pub(super) fn open_context(&mut self, on: On, rels: Vec<String>, at: Point<Pixels>, window: &mut Window, cx: &mut Context<Self>) {
        if self.open.is_none() || !self.loaded || !self.dialogs.is_empty() {
            return;
        }
        self.close_quick(cx);
        self.finish_rename(false, cx);
        self.close_finder(cx);
        self.menu = Menu::None;
        window.focus(&self.focus, cx);
        let fixed = |id: &str, name: String, key, tick| Row { id: id.into(), name, key, off: false, tick };
        let rows = match on {
            On::Path => vec![fixed("full-paths", "絶対パスを表示".into(), "", Some(self.prefs.full_paths)), fixed("copy-path", "パスをコピー".into(), "", Some(false))],
            On::Tag => {
                let lit = self.tabs.cur().filter.tags.contains(&rels[0]);
                vec![fixed("tag-filter", "このタグで絞り込む".into(), "", Some(lit)), fixed("tag-name", "名前を変更・統合…".into(), "F2", Some(false))]
            }
            _ => vec![],
        };
        if !rows.is_empty() {
            let folder = self.tabs.cur().p.folder.clone();
            self.context = Some(ContextMenu { at, on, rels, folder, rows, hot: None });
            return cx.notify();
        }
        let folder = match on {
            On::Tree => rels[0].clone(),
            _ => self.tabs.cur().p.folder.clone(),
        };
        let kinds: Vec<(Kind, String)> = rels.iter().filter_map(|r| self.entries.get(r)).map(|e| (e.kind, e.ext().to_string())).collect();
        let list = if on == On::Blank { &self.menu_set.blank } else { &self.menu_set.items };
        let paste = files::can_paste();
        let mut ids = shown(list, |id| self.offered(id, on, &rels, &kinds));
        if on == On::Favorite {
            let line = (!ids.is_empty()).then(|| LINE.to_string());
            ids.splice(0..0, ["label", "favorite"].map(str::to_string).into_iter().chain(line));
        }
        // Always there, so that an emptied menu can be filled again.
        if !ids.is_empty() {
            ids.push(LINE.into());
        }
        ids.push("edit".into());
        let rows = ids.into_iter().map(|id| {
            let (mut name, key) = match id.as_str() {
                "label" => ("お気に入りの表示名を変更".into(), "F2"),
                "edit" => ("メニューを編集…".into(), ""),
                "favorite" if on == On::Favorite => ("お気に入りから外す".into(), "Delete"),
                _ => self.menu_set.label(&id),
            };
            let mut off = false;
            match id.as_str() {
                "undo" | "redo" => match self.undo_title(id == "redo") {
                    Some(t) => name = format!("{name}（{t}）"),
                    None => off = true,
                },
                "paste" => off = !paste,
                _ => {
                    if self.menu_set.tool(&id).is_some_and(|t| !t.path().is_file()) {
                        name += "（プログラムが見つかりません）";
                        off = true;
                    }
                }
            }
            Row { id, name, key, off, tick: None }
        }).collect();
        self.context = Some(ContextMenu { at, on, rels, folder, rows, hot: None });
        cx.notify();
    }

    fn offered(&self, id: &str, on: On, rels: &[String], kinds: &[(Kind, String)]) -> bool {
        let (one, blank) = (rels.len() == 1, on == On::Blank);
        let dir = one && (rels[0].is_empty() || kinds.first().is_some_and(|k| k.0 == Kind::Dir));
        // The project's own folder stays where it is, and so does a favourite whose file is gone.
        let movable = !rels.is_empty() && kinds.len() == rels.len() && !rels.iter().any(|r| r.is_empty());
        match id {
            "open" => one && (dir || movable),
            "open-tab" => dir,
            "quick" => on == On::Items && one && !dir,
            "cut" | "delete" => movable && on != On::Favorite,
            "copy" | "zip" => movable,
            "paste" => blank || dir,
            "copy-path" | "windows" => true,
            "rename" => movable && one && on != On::Favorite,
            "new-folder" => blank || on == On::Tree,
            "unpack" | "unpack-here" => movable && !dir && rels.iter().zip(kinds).all(|(r, k)| k.0 != Kind::Dir && is_archive(r.as_ref())),
            "favorite" => movable && on != On::Favorite,
            "reveal" => blank || dir || one && movable,
            "undo" | "redo" => true,
            "select-all" => blank,
            _ => self.menu_set.tool(id).is_some_and(|t| t.fits(&kinds.iter().map(|k| (k.0, k.1.as_str())).collect::<Vec<_>>())),
        }
    }

    /// Right button on an item: the selection it belongs to, or it alone.
    pub(super) fn context_on_item(&mut self, rel: &str, at: Point<Pixels>, window: &mut Window, cx: &mut Context<Self>) {
        let v = self.tabs.cur_mut();
        if !v.selected.contains(rel) {
            v.selected = [rel.to_string()].into();
        }
        v.anchor = Some(rel.to_string());
        let rels = self.selection();
        self.open_context(On::Items, rels, at, window, cx);
    }

    /// Shift+F10 and the menu key.
    pub(super) fn context_by_key(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let rels = self.selection();
        let (on, b) = if rels.is_empty() { (On::Blank, self.pane_at[self.tabs.tab().at].get()) } else { (On::Items, self.anchor_at.get()) };
        let at = if on == On::Blank { b.origin + point(s(40.0), s(60.0)) } else { b.center() };
        self.open_context(on, rels, at, window, cx);
        self.context_step(1);
    }

    fn context_step(&mut self, by: isize) {
        let Some(c) = &mut self.context else { return };
        let n = c.rows.len() as isize;
        let mut i = c.hot.map_or(if by > 0 { -1 } else { n }, |h| h as isize);
        for _ in 0..n {
            i = (i + by).rem_euclid(n);
            if c.rows[i as usize].id != LINE && !c.rows[i as usize].off {
                c.hot = Some(i as usize);
                return;
            }
        }
    }

    pub(super) fn context_key(&mut self, e: &KeyDownEvent, window: &mut Window, cx: &mut Context<Self>) {
        cx.stop_propagation();
        match e.keystroke.key.as_str() {
            "down" => self.context_step(1),
            "up" => self.context_step(-1),
            "enter" | "space" => {
                if let Some(h) = self.context.as_ref().and_then(|c| c.hot) {
                    self.choose(h, window, cx);
                }
            }
            "escape" | "menu" => self.context = None,
            _ => {}
        }
        cx.notify();
    }

    fn choose(&mut self, row: usize, window: &mut Window, cx: &mut Context<Self>) {
        let Some(c) = self.context.take_if(|c| c.rows.get(row).is_some_and(|r| r.id != LINE && !r.off)) else { return };
        cx.notify();
        self.command(&c.rows[row].id, &c, window, cx);
    }

    fn command(&mut self, id: &str, c: &ContextMenu, window: &mut Window, cx: &mut Context<Self>) {
        let one = c.rels.first().cloned().unwrap_or_default();
        let dir = one.is_empty() || self.entries.get(&one).is_some_and(|e| e.kind == Kind::Dir);
        match id {
            "open" if dir => {
                self.clear_filter(cx);
                self.go(one, cx);
            }
            "open" => {
                if let Some(o) = &self.open {
                    cx.open_with_system(&o.project.abs(&one));
                }
            }
            "open-tab" => self.open_tab(one, cx),
            "quick" => self.open_quick(false, cx),
            "cut" | "copy" => self.copy_files(&c.rels, id == "cut", cx),
            "paste" => self.paste(if c.on == On::Blank { &c.folder } else { &one }, cx),
            "copy-path" => self.copy_paths(if matches!(c.on, On::Blank | On::Path) { &[] } else { &c.rels }, cx),
            "rename" => self.start_rename(if c.on == On::Tree { files::TREE } else { self.tabs.cur().id }, one, window, cx),
            "delete" => self.delete(&c.rels, cx),
            "new-folder" => self.new_folder(&c.folder, cx),
            "zip" => self.zip(&c.rels, cx),
            "unpack" | "unpack-here" => self.unpack(&c.rels, id == "unpack-here", cx),
            "favorite" if c.on == On::Favorite => self.unfavorite(&one, cx),
            "favorite" => self.toggle_favorite_of(&c.rels, cx),
            "label" => self.start_naming(SideRow::Favorite(one), window, cx),
            "tag-name" => self.start_naming(SideRow::Tag(one), window, cx),
            "tag-filter" => self.toggle_tag_filter(&one, cx),
            "full-paths" => {
                self.prefs.full_paths = !self.prefs.full_paths;
                cx.notify();
            }
            "reveal" => {
                if let Some(o) = &self.open {
                    cx.reveal_path(&o.project.abs(if c.on == On::Blank { &c.folder } else { &one }));
                }
            }
            "undo" | "redo" => self.undo(id == "redo", cx),
            "select-all" => self.select_all(cx),
            "windows" => self.windows_menu(if c.on == On::Blank { &[] } else { &c.rels }, &c.folder, c.at, window, cx),
            "edit" => self.show_dialog(Dialog::Menu { blank: c.on == On::Blank }, window, cx),
            _ => {
                if let (Some(t), Some(o)) = (self.menu_set.tool(id), &self.open) {
                    let files: Vec<_> = c.rels.iter().map(|r| o.project.abs(r)).collect();
                    match t.start(&files, &o.project.abs(&c.folder)) {
                        Ok(()) => self.note = Some(format!("起動しました: {}", t.name)),
                        Err(e) => self.error = Some(e),
                    }
                }
            }
        }
    }

    #[cfg(test)]
    pub(super) fn context_ids(&self) -> Vec<(String, bool)> {
        self.context.iter().flat_map(|c| c.rows.iter().map(|r| (r.id.clone(), !r.off))).collect()
    }

    pub(super) fn context_menu(&self, cx: &mut Context<Self>) -> Option<AnyElement> {
        let c = self.context.as_ref()?;
        let t = th();
        let rows = c.rows.iter().enumerate().map(|(i, r)| {
            if r.id == LINE {
                return div().h(px(1.0)).mx(s(6.0)).my(s(4.0)).bg(rgb(t.raised_edge)).into_any_element();
            }
            div().id(("context", i)).flex().items_center().gap(s(20.0)).h(s(26.0)).px(s(12.0)).text_size(s(t.size_list)).text_color(rgb(if r.off { t.dim } else { t.item }))
                .when(r.off, |d| d.opacity(0.6))
                .when(!r.off, |d| d.cursor_pointer().hover(|x| x.bg(rgb(t.hover))).on_click(cx.listener(move |m, _, w, cx| m.choose(i, w, cx))))
                .when(c.hot == Some(i), |d| d.bg(rgb(t.hover)))
                .when_some(r.tick, |d, on| d.gap(s(8.0)).child(div().w(s(14.0)).flex_none().child(if on { "✓" } else { "" })))
                .child(text(r.name.clone()).flex_1().min_w_0())
                .child(div().flex_none().text_size(s(t.size_small)).text_color(rgb(t.faint)).child(r.key))
                .into_any_element()
        });
        let list = div().id("context-menu").occlude().w(s(if matches!(c.on, On::Path | On::Tag) { 210.0 } else { 310.0 })).max_h(s(600.0)).overflow_y_scroll().py(s(4.0)).bg(rgb(t.raised)).border_1().border_color(rgb(t.raised_edge)).rounded(s(t.r_band)).shadow_lg()
            .on_mouse_down_out(cx.listener(|m, _, _, cx| {
                m.context = None;
                cx.notify();
            }))
            .children(rows);
        Some(deferred(anchored().position(c.at).snap_to_window_with_margin(px(6.0)).child(list)).with_priority(2).into_any_element())
    }
}
