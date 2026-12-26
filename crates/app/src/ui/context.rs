//! The context menu: what it shows for what was clicked, and what its commands do.
use super::dialog::Dialog;
use super::memory::{COLUMNS, NAME, column_name};
use super::frame::text;
use super::places::{COLORS, coll_of};
use super::sidebar::{Section, SideRow};
use super::*;
use crate::launch::How;
use crate::menu::{LINE, shown};
use super::shelf::real;
use clio_catalog::{BAR, GAP, ROOT, is_bar, is_program};
use clio_files::archive::is_archive;

const BAR_HERE: &str = "ここに区切り棒を入れる";
const GAP_HERE: &str = "ここにすき間を入れる";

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
    /// Something on this tab of the shelf.
    Shelf(u64),
    ShelfTab,
    /// Saved shelves, to open and close in the part of the shelf used last.
    Saved,
    /// That part itself.
    ShelfPart,
    /// The empty part of the shelf, and its button.
    ShelfAdd,
    Coll,
    /// The button of the collections.
    CollAdd,
    /// The side bar itself.
    Side,
    /// Which filters the folder offers.
    Offers,
    /// An own filter in the row of filters.
    Chip,
    /// Lists that follow from a command: collections to choose from, and colours.
    Collect,
    Color,
    /// Programs for a file.
    OpenWith,
    /// The heads of the list.
    Columns,
    /// A browser tab of two panes.
    Tab,
    Sort,
}

struct Row {
    /// `-` for a line.
    id: String,
    name: String,
    key: SharedString,
    /// It cannot be used now.
    off: bool,
    /// Switched on or off; none for commands.
    tick: Option<bool>,
    color: Option<u32>,
}

/// Id of a line of text that is no command.
const SAY: &str = "=";

fn row(id: impl Into<String>, name: impl Into<String>, key: impl Into<SharedString>, tick: Option<bool>) -> Row {
    Row { id: id.into(), name: name.into(), key: key.into(), off: false, tick, color: None }
}

fn off_unless(on: bool, r: Row) -> Row {
    Row { off: !on, ..r }
}

fn say(name: impl Into<String>) -> Row {
    Row { off: true, ..row(SAY, name, "", None) }
}

fn line() -> Row {
    row(LINE, "", "", None)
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
        if let Some(rows) = self.fixed_rows(on, &rels) {
            let folder = self.tabs.cur().p.folder.clone();
            self.context = Some(ContextMenu { at, on, rels, folder, rows, hot: None });
            return cx.notify();
        }
        let folder = match on {
            On::Tree => rels[0].clone(),
            _ => self.tabs.cur().p.folder.clone(),
        };
        let kinds: Vec<(Kind, String)> = rels.iter().filter_map(|r| self.entry(r)).map(|e| (e.kind, e.ext().to_string())).collect();
        let list = if on == On::Blank { &self.menu_set.blank } else { &self.menu_set.items };
        let paste = files::can_paste();
        let mut ids = shown(list, |id| self.offered(id, on, &rels, &kinds));
        let own = self.own_coll().is_some() && on == On::Items;
        let first: &[&str] = match on {
            On::Favorite if !kinds.is_empty() && kinds[0].0 != Kind::Dir => &["goto", "label", "favorite"],
            On::Favorite => &["label", "favorite"],
            On::Shelf(_) if !kinds.is_empty() && kinds[0].0 != Kind::Dir => &["goto", "label", "bar-here", "gap-here", "unshelve"],
            On::Shelf(_) => &["label", "bar-here", "gap-here", "unshelve"],
            On::Tree if self.is_root(&rels[0]) => &["drop-root"],
            On::Items if own => &["uncollect"],
            _ => &[],
        };
        if !first.is_empty() {
            let line = (!ids.is_empty()).then(|| LINE.to_string());
            ids.splice(0..0, first.iter().map(|x| x.to_string()).chain(line));
        }
        // Always there, so that an emptied menu can be filled again.
        if !ids.is_empty() {
            ids.push(LINE.into());
        }
        ids.push("edit".into());
        let rows = ids.into_iter().map(|id| {
            let mut name: String = match id.as_str() {
                "edit" => "メニューを編集…".into(),
                "goto" => "置いてあるフォルダを開く".into(),
                "label" if matches!(on, On::Shelf(_)) => "シェルフの表示名を変更".into(),
                "label" => "お気に入りの表示名を変更".into(),
                "bar-here" => BAR_HERE.into(),
                "gap-here" => GAP_HERE.into(),
                "favorite" if on == On::Favorite => "お気に入りから外す".into(),
                "unshelve" => "シェルフから外す".into(),
                "drop-root" => "外部フォルダの登録を外す".into(),
                "uncollect" => "コレクションから外す".into(),
                "delete" if coll_of(&folder).is_some() && on == On::Items => format!("ファイルを{}", self.menu_set.label(&id)),
                _ => self.menu_set.label(&id),
            };
            let key = match id.as_str() {
                "label" => self.set.keys.of("rename"),
                "favorite" if on == On::Favorite => "Delete",
                "unshelve" | "uncollect" => "Delete",
                "delete" if coll_of(&folder).is_some() && on == On::Items => "",
                // These keys mean the files, not what is on the shelf or in the side bar.
                "rename" | "quick" | "favorite" | "shelf" | "collect" | "copy-var" | "copy-path" | "reveal" if !matches!(on, On::Items | On::Blank) => "",
                id if crate::keys::command(id).is_some() => self.set.keys.of(id),
                id => crate::menu::fixed_key(id),
            }.to_string();
            let mut off = false;
            match id.as_str() {
                "undo" | "redo" => match self.undo_title(id == "redo") {
                    Some(t) => name = format!("{name}（{t}）"),
                    None => off = true,
                },
                "paste" => off = !paste,
                "copy-var" if rels.iter().any(|r| outside(r)) || rels.is_empty() && outside(&folder) => {
                    name += "（プロジェクトの外では使えません）";
                    off = true;
                }
                _ => {
                    if self.menu_set.tool(&id).is_some_and(|t| !t.path().is_file()) {
                        name += "（プログラムが見つかりません）";
                        off = true;
                    }
                }
            }
            Row { off, ..row(id, name, key, None) }
        }).collect();
        self.context = Some(ContextMenu { at, on, rels, folder, rows, hot: None });
        cx.notify();
    }

    /// A registered folder outside of the project.
    fn is_root(&self, rel: &str) -> bool {
        self.external.dirs.iter().any(|d| d == rel)
    }

    /// Rows of the menus that the user does not edit.
    fn fixed_rows(&self, on: On, rels: &[String]) -> Option<Vec<Row>> {
        let one = rels.first().map_or("", String::as_str);
        let off = |on: bool, r: Row| Row { off: !on, ..r };
        let v = self.tabs.cur();
        let folder = &v.p.folder;
        let rename = self.set.keys.of("rename").to_string();
        Some(match on {
            On::Shelf(tab) if is_bar(one) => {
                let n = self.shelves.tab(tab).map_or(0, |t| t.items.len());
                let i = self.shelves.tab(tab).and_then(|t| t.items.iter().position(|i| i.place.path == one)).unwrap_or(0);
                vec![
                    row("bar-turn", if one.starts_with(BAR) { "すき間に変える" } else { "区切り棒に変える" }, "", None),
                    off(i > 0, row("bar-left", "左へ", "Alt+←", None)),
                    off(i + 1 < n, row("bar-right", "右へ", "Alt+→", None)),
                    line(),
                    row("bar-here", BAR_HERE, "", None),
                    row("gap-here", GAP_HERE, "", None),
                    line(),
                    row("unshelve", "削除", "Delete", None),
                ]
            }
            On::Columns => {
                let now = self.columns_in(&v.p);
                let ticks = COLUMNS.iter().filter(|c| c.0 != NAME).map(|c| row(format!("column:{}", c.0), c.1, "", Some(now.contains(&c.0))));
                // About the head that was clicked.
                let ways = now.iter().position(|c| *c == one).into_iter().flat_map(|i| {
                    let name = column_name(one);
                    [off(i > 0, row("column-left", format!("「{name}」を左へ"), "", None)), off(i + 1 < now.len(), row("column-right", format!("「{name}」を右へ"), "", None)), row("column-fit", format!("「{name}」の幅を中身に合わせる"), "", None), row("column-width", format!("「{name}」の幅を ←→ で変える"), "", None), line()]
                });
                [say("表示する列")].into_iter().chain(ways).chain(ticks).chain([line(), row("columns-order", "初期の列と幅に戻す", "", None)]).collect()
            }
            On::Sort => {
                let keys = find::SORTS.iter().enumerate().map(|(i, x)| row(format!("sort:{i}"), x.1, "", Some(v.p.sort == x.0)));
                [say("並び順")].into_iter().chain(keys).chain([line(), row("sort-up", "昇順 ▴", "", Some(!v.p.descending)), row("sort-down", "降順 ▾", "", Some(v.p.descending))]).collect()
            }
            On::Path => vec![row("full-paths", "絶対パスを表示", "", Some(self.prefs.full_paths)), row("copy-path", "パスをコピー", "", Some(false)), off(!outside(folder) && coll_of(folder).is_none(), row("copy-var", "変数つきパスをコピー", "", Some(false))), off(!outside(folder) && coll_of(folder).is_none(), row("shelf-here", "このフォルダをシェルフに追加", "", Some(false)))],
            On::Tag => vec![row("tag-filter", "このタグを検索", "", Some(v.query.tags.contains(one))), row("tag-name", "名前を変更・統合…", rename.clone(), Some(false))],
            On::ShelfTab => [row("name", "名前を変更", rename.clone(), None), row("shelf-close", "閉じる（保存は残ります）", "中クリック", None), line()].into_iter()
                .chain(self.part_rows()).chain([line(), row("shelf-new", "新しいシェルフを作る", "", None), line(), row("drop", "削除…", "", None)]).collect(),
            On::Tab => vec![row("apart", "別々のタブに分ける", self.set.keys.of("apart").to_string(), None)],
            On::ShelfPart => self.part_rows(),
            On::Saved => {
                let p = self.part();
                let open = self.open_shelves(p);
                let saved = self.shelves.tabs.iter().map(|t| row(format!("saved:{}", t.id), format!("{}{}", t.name, self.also_open(p, t.id)), "", Some(open.contains(&t.id))));
                let none = self.shelves.tabs.is_empty().then(|| say("まだありません"));
                [say("保存したシェルフ")].into_iter().chain(none).chain(saved).chain([line(), row("shelf-new", "新しいシェルフを作る", "", None)]).collect()
            }
            On::ShelfAdd => vec![
                off(!v.selected.is_empty(), row("shelf-selected", "選択中のものを追加", "", None)),
                off(coll_of(folder).is_none() && !outside(folder), row("shelf-here", "開いているフォルダを追加", "", None)),
                line(),
                row("shelf-dirs", "フォルダを選んで追加…", "", None),
                row("shelf-files", "アセットを選んで追加…", "", None),
                row("shelf-apps", "アプリやショートカットを選んで追加…", "", None),
                line(),
                row("bar-here", BAR_HERE, "", None),
                row("gap-here", GAP_HERE, "", None),
                line(),
                row("shelf-new", "新しいシェルフを作る", "", None),
            ],
            On::Coll => {
                let own = one.parse::<u64>().is_ok();
                let mut rows = vec![row("coll-open", "開く", "Enter", None), off(own, row("name", "名前を変更", rename.clone(), None))];
                if self.lost_in(one) > 0 {
                    rows.push(row("coll-lost", format!("見つからない {} 件を外す", self.lost_in(one)), "", None));
                }
                rows.extend([line(), off(own, row("drop", "コレクションを削除（ファイルは残ります）", "Delete", None))]);
                rows
            }
            On::CollAdd => vec![
                off(!v.selected.is_empty(), row("coll-with", "選択中のファイルで作る", "", None)),
                row("coll-new", "空のコレクションを作る", "", None),
                off(v.narrowed(), row("save-rule", if v.searching() || !v.narrowed() { "いまの検索を「条件のコレクション」に" } else { "いまのフィルタを「条件のコレクション」に" }, "", None)),
            ],
            On::Collect => {
                let own: Vec<_> = self.colls.list.iter().filter(|c| c.rule.is_none()).map(|c| row(format!("into:{}", c.id), c.name.clone(), "", None)).collect();
                let gap = (!own.is_empty()).then(line);
                [say("コレクションに追加")].into_iter().chain(own).chain(gap).chain([row("coll-with", "新しいコレクション…", "", None)]).collect()
            }
            On::OpenWith => {
                let apps = self.apps.iter().flatten().enumerate().map(|(i, a)| row(format!("with:{i}"), a.name.clone(), "", None));
                let wait = self.apps.is_none().then(|| off(false, row("wait", "調べています…", "", None)));
                let gap = self.apps.as_ref().is_none_or(|a| !a.is_empty()).then(line);
                [say("プログラムから開く")].into_iter().chain(apps).chain(wait).chain(gap).chain([row("with-ask", "別のプログラムを選択…", "", None)]).collect()
            }
            On::Color => {
                let now = rels.iter().map(|r| self.folders.color(r)).collect::<HashSet<_>>();
                let is = |c: Option<u32>| Some(now.len() == 1 && now.contains(&c));
                let colors = COLORS.iter().map(|(n, c)| Row { color: Some(*c), ..row(format!("paint:{c}"), *n, "", is(Some(*c))) });
                [say("フォルダの色")].into_iter().chain(colors).chain([line(), Row { color: Some(th().folder[0]), ..row("paint:", "既定に戻す", "", is(None)) }]).collect()
            }
            On::Side => [say("表示する欄")].into_iter().chain(self.sections().into_iter().map(|x| row(format!("section:{}", x.key()), x.title(), "", Some(self.is_shown(x))))).collect(),
            On::Offers => {
                let set = self.shown_in(folder);
                let each = self.set.remember.filters;
                let own = set.is_some_and(|x| x.0 == folder || !each);
                let from = match set {
                    _ if !each => "すべてのフォルダで共通です".to_string(),
                    Some(_) if own => "このフォルダの設定です。下のフォルダにも引き継がれます".to_string(),
                    Some((d, _)) => format!("「{}」の設定を引き継いでいます", self.place_name(d)),
                    None => "まだ設定なし。変えると下のフォルダにも効きます".into(),
                };
                let is = |id: &String| set.is_none_or(|x| x.1.contains(id));
                let all = self.all_filters().into_iter().map(|(id, name, c, my)| Row { color: Some(c), tick: Some(is(&id)), ..row(format!("offer:{id}"), name, if my { "マイフィルタ" } else { "標準" }, None) });
                [say("このフォルダに表示するフィルタ"), say(from)].into_iter().chain(all).chain([
                    line(),
                    row("offer-all", "すべて表示", "", None),
                    off(own, row("offer-parent", if folder.is_empty() || !each { "設定を消す" } else { "親の設定に戻す" }, "", None)),
                    line(),
                    row("filter-new", "＋ マイフィルタを作る…", "", None),
                ]).collect()
            }
            On::Chip => vec![
                row("filter-edit", "編集…", "", None),
                row("filter-copy", "複製", "", None),
                row("filter-left", "左へ", "", None),
                row("filter-right", "右へ", "", None),
                line(),
                row("filter-drop", "削除", "", None),
            ],
            _ => return None,
        })
    }

    fn offered(&self, id: &str, on: On, rels: &[String], kinds: &[(Kind, String)]) -> bool {
        let (one, blank) = (rels.len() == 1, on == On::Blank);
        let dir = one && (rels[0].is_empty() || kinds.first().is_some_and(|k| k.0 == Kind::Dir));
        // The project's own folder stays where it is, and so does a favourite whose file is gone.
        let movable = !rels.is_empty() && kinds.len() == rels.len() && !rels.iter().any(|r| r.is_empty());
        // Short cuts are not the thing itself, and a registered folder keeps its place.
        let link = matches!(on, On::Favorite | On::Shelf(_));
        let root = on == On::Tree && self.is_root(&rels[0]);
        let mine = movable && !rels.iter().any(|r| outside(r));
        if blank && coll_of(&self.tabs.cur().p.folder).is_some() {
            return ["undo", "redo", "select-all"].contains(&id);
        }
        if let (On::Shelf(_), [p]) = (on, rels) {
            if p == ROOT {
                return ["open", "open-tab", "paste", "copy-path", "copy-var", "windows", "reveal"].contains(&id);
            }
            if outside(p) && is_program(p) {
                return ["open", "copy-path", "windows", "reveal"].contains(&id);
            }
        }
        match id {
            "open" => one && (dir || movable),
            "open-tab" => dir,
            "open-with" => one && !dir && movable,
            "quick" => on == On::Items && one && !dir,
            "cut" | "delete" => movable && !link && !root,
            "copy" | "zip" => movable,
            "paste" => blank || dir,
            "copy-path" | "copy-var" | "windows" => true,
            "rename" => movable && one && !link && !root,
            "new-folder" => blank || on == On::Tree,
            "unpack" | "unpack-here" => movable && !dir && rels.iter().zip(kinds).all(|(r, k)| k.0 != Kind::Dir && is_archive(r.as_ref())),
            "favorite" => mine && on != On::Favorite,
            "shelf" => (mine || on == On::Tree && rels[0].is_empty()) && !matches!(on, On::Shelf(_)),
            "collect" => mine && kinds.iter().any(|k| k.0 != Kind::Dir),
            "color" => mine && kinds.iter().all(|k| k.0 == Kind::Dir),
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
            // Moves the column that the keyboard is at.
            "left" | "right" => {
                let id = self.context.as_ref().filter(|c| c.on == On::Columns).and_then(|c| c.rows.get(c.hot?)).and_then(|r| r.id.strip_prefix("column:")).map(str::to_string);
                if let Some(id) = id {
                    self.nudge_column(&id, if e.keystroke.key == "left" { -1 } else { 1 }, cx);
                }
            }
            _ => {}
        }
        cx.notify();
    }

    pub(super) fn choose(&mut self, row: usize, window: &mut Window, cx: &mut Context<Self>) {
        let Some(mut c) = self.context.take_if(|c| c.rows.get(row).is_some_and(|r| r.id != LINE && !r.off)) else { return };
        cx.notify();
        self.command(&c.rows[row].id, &c, window, cx);
        // Where several things are switched on and off, the menu stays.
        if matches!(c.on, On::Side | On::Offers | On::Columns | On::Saved) && !["filter-new", "column-width", "shelf-new"].contains(&c.rows[row].id.as_str()) {
            c.rows = self.fixed_rows(c.on, &c.rels).unwrap_or_default();
            c.hot = Some(row);
            self.context = Some(c);
        }
    }

    pub(super) fn context_is(&self, on: On, rel: &str) -> bool {
        self.context.as_ref().is_some_and(|c| c.on == on && c.rels.first().is_some_and(|r| r == rel))
    }

    /// What the rows are made of has changed.
    pub(super) fn refresh_context(&mut self) {
        let Some(mut c) = self.context.take() else { return };
        if let Some(rows) = self.fixed_rows(c.on, &c.rels) {
            // The keyboard stays at the row it was at.
            c.hot = c.hot.and_then(|h| rows.iter().position(|r| r.id == c.rows[h].id));
            c.rows = rows;
        }
        self.context = Some(c);
    }

    /// About the part of the shelf used last, and the shelf it shows.
    fn part_rows(&self) -> Vec<Row> {
        let (p, n) = (self.part(), self.parts());
        let shown = self.shown_shelf(p);
        let name = shown.and_then(|t| self.shelves.tab(t)).map(|t| t.name.clone());
        vec![
            off_unless(n < super::splits::PARTS, row("shelf-split", name.map_or("右に分割".into(), |x| format!("「{x}」を右に分割")), "", None)),
            off_unless(p > 0 && shown.is_some(), row("shelf-left", "左のシェルフへ", "", None)),
            off_unless(p + 1 < n && shown.is_some(), row("shelf-right", "右のシェルフへ", "", None)),
            off_unless(n > 1, row("shelf-edge", "分割の幅を ←→ で変える", "", None)),
            off_unless(n > 1, row("shelf-unsplit", "分割を閉じる", "", None)),
        ]
    }

    fn command(&mut self, id: &str, c: &ContextMenu, window: &mut Window, cx: &mut Context<Self>) {
        let own = c.rels.first().cloned().unwrap_or_default();
        let one = real(&own).to_string();
        let rels: Vec<String> = c.rels.iter().map(|r| real(r).to_string()).collect();
        let dir = one.is_empty() || self.entry(&one).is_some_and(|e| e.kind == Kind::Dir);
        let number = one.parse::<u64>().unwrap_or(0);
        if let Some((what, x)) = id.split_once(':').filter(|x| x.0 != "tool") {
            match what {
                "column" => self.turn_column(x, cx),
                "saved" => self.turn_shelf(x.parse().unwrap_or(0), cx),
                "sort" => {
                    if let Some(k) = x.parse::<usize>().ok().and_then(|i| find::SORTS.get(i)).filter(|k| self.tabs.cur().p.sort != k.0) {
                        self.sort_by(k.0, cx);
                    }
                }
                "with" => {
                    if let Some(a) = x.parse::<usize>().ok().and_then(|i| self.apps.as_ref()?.get(i)).cloned() {
                        self.launch(&one, if a.id.is_none() { How::Default } else { How::With(a) }, cx);
                    }
                }
                "into" => self.collect(x.parse().unwrap_or(0), &c.rels, cx),
                "paint" => self.paint(&c.rels, x.parse().ok(), cx),
                "section" => {
                    if let Some(sec) = Section::ALL.into_iter().find(|s| s.key() == x) {
                        self.toggle_section(sec, cx);
                    }
                }
                _ => self.offer(&c.folder, x, cx),
            }
            return;
        }
        match id {
            "open" if dir => self.open_place(one, cx),
            "open" => self.open_files(&[one], false, window, cx),
            "open-with" => {
                self.find_apps(&one, cx);
                self.open_context(On::OpenWith, vec![one], c.at, window, cx);
            }
            "with-ask" => self.launch(&one, How::Ask, cx),
            "goto" => self.show_in_folder(one, window, cx),
            "open-tab" => self.open_tab(one, cx),
            "quick" => self.open_quick(false, cx),
            "cut" | "copy" => self.copy_files(&c.rels, id == "cut", cx),
            "paste" => self.paste(if c.on == On::Blank { &c.folder } else { &one }, cx),
            "copy-path" => self.copy_paths(if matches!(c.on, On::Blank | On::Path) { &[] } else { &rels }, cx),
            "copy-var" => self.copy_var(if matches!(c.on, On::Blank | On::Path) { &[] } else { &rels }, window, cx),
            "columns-order" => self.first_columns(cx),
            "column-width" => self.edge_by_key(&one, cx),
            "column-fit" => {
                if let Some(id) = self.columns_in(&self.tabs.cur().p).into_iter().find(|c| *c == one) {
                    self.fit_column(self.tabs.tab().at, id, window, cx)
                }
            }
            "column-left" | "column-right" => self.nudge_column(&one, if id == "column-left" { -1 } else { 1 }, cx),
            "sort-up" | "sort-down" => self.sort_now(self.tabs.cur().p.sort, id == "sort-down", cx),
            "bar-here" | "gap-here" => {
                let tab = if let On::Shelf(t) = c.on { Some(t) } else { None };
                self.add_bar(tab, &own, if id == "bar-here" { BAR } else { GAP }, window, cx);
            }
            "bar-turn" | "bar-left" | "bar-right" => {
                if let On::Shelf(t) = c.on {
                    match id {
                        "bar-turn" => self.turn_bar(t, &one, cx),
                        _ => self.nudge_shelved(t, &one, if id == "bar-left" { -1 } else { 1 }, cx),
                    }
                    window.focus(&self.shelf.focus, cx);
                }
            }
            "rename" => self.start_rename(if c.on == On::Tree { files::TREE } else { self.tabs.cur().id }, one, window, cx),
            "delete" => self.delete(&c.rels, cx),
            "new-folder" => self.new_folder(&c.folder, cx),
            "zip" => self.zip(&c.rels, cx),
            "unpack" | "unpack-here" => self.unpack(&c.rels, id == "unpack-here", cx),
            "favorite" if c.on == On::Favorite => self.unfavorite(&one, cx),
            "favorite" => self.toggle_favorite_of(&c.rels, cx),
            "shelf" => self.add_to_shelf(&rels, None, usize::MAX, cx),
            "collect" => self.open_context(On::Collect, c.rels.clone(), c.at, window, cx),
            "color" => self.open_context(On::Color, c.rels.clone(), c.at, window, cx),
            "label" => self.start_naming(if let On::Shelf(t) = c.on { SideRow::ShelfItem(t, own) } else { SideRow::Favorite(one) }, window, cx),
            "name" => self.start_naming(if c.on == On::Coll { SideRow::Coll(one) } else { SideRow::ShelfTab(number) }, window, cx),
            "drop" if c.on == On::Coll => self.delete_coll(&one, cx),
            "drop" => self.ask_drop_shelf(number, window, cx),
            "shelf-close" => self.close_shelf(self.part(), number, cx),
            "apart" => self.apart(number as usize, cx),
            "shelf-split" => self.split_shelf(cx),
            "shelf-unsplit" => self.unsplit_shelf(cx),
            "shelf-left" | "shelf-right" => {
                let p = self.part();
                if let (Some(tab), Some(to)) = (self.shown_shelf(p), p.checked_add_signed(if id == "shelf-left" { -1 } else { 1 })) {
                    self.move_shelf_to(p, tab, to, usize::MAX, cx);
                }
            }
            "shelf-edge" => {
                let n = self.parts();
                self.shelf.at = Some(SideRow::ShelfEdge(self.part().min(n.saturating_sub(2))));
                window.focus(&self.shelf.focus, cx);
                self.note = Some("←→ で分割の幅を変えられます（Esc で終わり）".into());
            }
            "unshelve" => {
                if let On::Shelf(t) = c.on {
                    self.unshelve(t, &own, cx);
                }
            }
            "shelf-new" => self.new_shelf(window, cx),
            "shelf-selected" => self.add_to_shelf(&self.selection(), None, usize::MAX, cx),
            "shelf-here" => self.add_to_shelf(&[c.folder.clone()], None, usize::MAX, cx),
            "shelf-dirs" | "shelf-files" => self.pick_for_shelf(id == "shelf-files", window, cx),
            "shelf-apps" => self.pick_apps(window, cx),
            "drop-root" => self.drop_root(&one, cx),
            "uncollect" => {
                if let Some(i) = self.own_coll() {
                    self.uncollect(i, &c.rels, cx);
                }
            }
            "coll-open" => self.open_place(format!("{}{one}", places::COLL), cx),
            "coll-lost" => self.uncollect_lost(number, cx),
            "coll-new" => self.new_coll(&[], window, cx),
            "coll-with" => {
                let rels = if c.on == On::Collect { c.rels.clone() } else { self.selection() };
                self.new_coll(&rels, window, cx);
            }
            "save-rule" => self.save_rule(window, cx),
            "offer-all" => {
                let all = self.all_filters().into_iter().map(|f| f.0).collect();
                self.set_offers(&c.folder, Some(all), cx);
            }
            "offer-parent" => self.set_offers(&c.folder, None, cx),
            "filter-new" => self.open_form(0, window, cx),
            "filter-edit" => self.open_form(number, window, cx),
            "filter-copy" => self.copy_filter(number, cx),
            "filter-left" | "filter-right" => self.move_filter(number, if id == "filter-left" { -1 } else { 1 }, cx),
            "filter-drop" => self.delete_filter(number, cx),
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
            "windows" => self.windows_menu(if c.on == On::Blank { &[] } else { &rels }, &c.folder, c.at, window, cx),
            "edit" => self.show_dialog(Dialog::Menu { blank: c.on == On::Blank }, window, cx),
            _ => {
                if let (Some(t), Some(o)) = (self.menu_set.tool(id), &self.open) {
                    let files: Vec<_> = c.rels.iter().map(|r| o.project.abs(r)).collect();
                    let at = if coll_of(&c.folder).is_some() { "" } else { &c.folder };
                    match t.start(&files, &o.project.abs(at)) {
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
        let wide = match c.on {
            On::ShelfTab | On::ShelfPart | On::Saved => 270.0,
            On::Tag | On::Side | On::Color | On::Chip | On::Sort => 210.0,
            On::Path | On::Tab => 240.0,
            On::Offers => 330.0,
            _ => 310.0,
        };
        let rows = c.rows.iter().enumerate().map(|(i, r)| {
            if r.id == SAY {
                return div().px(s(12.0)).py(s(3.0)).text_size(s(t.size_small)).text_color(rgb(if i == 0 { t.heading } else { t.dim })).when(i == 0, |d| d.font_weight(FontWeight::BOLD)).child(r.name.clone()).into_any_element();
            }
            if r.id == LINE {
                return div().h(px(1.0)).mx(s(6.0)).my(s(4.0)).bg(rgb(t.raised_edge)).into_any_element();
            }
            div().id(("context", i)).flex().items_center().gap(s(20.0)).h(s(26.0)).px(s(12.0)).text_size(s(t.size_list)).text_color(rgb(if r.off { t.dim } else { t.item }))
                .when(r.off, |d| d.opacity(0.6))
                .when(!r.off, |d| d.cursor_pointer().group(LIT).hover(|x| x.bg(rgb(t.hover))).on_click(cx.listener(move |m, _, w, cx| m.choose(i, w, cx))))
                .when(c.hot == Some(i), |d| d.bg(rgb(t.hover)))
                .when_some(r.tick, |d, on| d.gap(s(8.0)).child(div().w(s(14.0)).flex_none().child(if on { "✓" } else { "" })))
                .when_some(r.color, |d, c| d.gap(s(8.0)).child(div().flex_none().size(s(10.0)).rounded(px(2.0)).bg(rgb(c))))
                .child(text(r.name.clone()).flex_1().min_w_0())
                .child(div().flex_none().text_size(s(t.size_small)).quiet(if c.hot == Some(i) { t.faint_on } else { t.faint }).child(r.key.clone()))
                .into_any_element()
        });
        let list = div().id("context-menu").occlude().w(s(wide)).max_h(s(600.0)).overflow_y_scroll().py(s(4.0)).bg(rgb(t.raised)).border_1().border_color(rgb(t.raised_edge)).rounded(s(t.r_band)).shadow_lg()
            .on_mouse_down_out(cx.listener(|m, _, _, cx| {
                m.context = None;
                cx.notify();
            }))
            .children(rows);
        Some(deferred(anchored().position(c.at).snap_to_window_with_margin(px(6.0)).child(list)).with_priority(2).into_any_element())
    }
}
