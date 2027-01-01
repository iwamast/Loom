//! The context menu: what it shows for what was clicked, and what its commands do.
use super::memory::{COLUMNS, NAME, column_name};
use super::frame::{text, tip};
use super::places::{COLL, coll_of};
use super::sidebar::{Section, SideRow};
use super::*;
use crate::launch::How;
use crate::menu::{Item, LINE, Scene, WIN, icon_of, shown, win_parts};
use super::winmenu::{WinMenu, wanted};
use super::shelf::real;
use clio_catalog::{BAR, GAP, ROOT, is_bar, is_program};
use clio_files::{MenuAsk, WinAsk};
use clio_files::archive::is_archive;
use std::time::Instant;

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
    /// The same for materials of Unreal.
    UeChip,
    /// Lists that follow from a command: collections to choose from.
    Collect,
    /// Programs for a file.
    OpenWith,
    /// The heads of the list.
    Columns,
    /// A browser tab.
    Tab,
    /// Saved workspaces and tabs, and what can be done with one of them.
    Spaces,
    Space(u64),
    Sort,
    /// Lists beside an entry of a menu: how the files are shown, a group of the user's own (by its place),
    /// "その他のオプション", and what lies below an entry of Windows.
    View,
    Group(usize),
    More,
    Win,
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
    /// Leads to a list beside it.
    sub: bool,
    /// Stands in the row of icons.
    icon: Option<&'static str>,
    /// An entry of Windows: whether it is in the first list, too.
    pin: Option<bool>,
}

/// Id of a line of text that is no command.
const SAY: &str = "=";

fn row(id: impl Into<String>, name: impl Into<String>, key: impl Into<SharedString>, tick: Option<bool>) -> Row {
    Row { id: id.into(), name: name.into(), key: key.into(), off: false, tick, color: None, sub: false, icon: None, pin: None }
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

/// What a menu is about.
#[derive(Clone)]
struct Ask {
    at: Point<Pixels>,
    on: On,
    rels: Vec<String>,
    folder: String,
}

/// One list. The first is the menu itself, each of the others lies beside an entry of the one before.
struct Level {
    on: On,
    rows: Vec<Row>,
    hot: Option<usize>,
    /// The entry it belongs to.
    from: usize,
    /// Below which entries of Windows.
    win: Vec<usize>,
    scroll: ScrollHandle,
    place: Rc<Cell<Bounds<Pixels>>>,
}

impl Level {
    fn new(on: On, rows: Vec<Row>, from: usize) -> Self {
        Self { on, rows, hot: None, from, win: vec![], scroll: ScrollHandle::new(), place: Rc::default() }
    }
}

pub(super) struct ContextMenu {
    ask: Ask,
    /// Which of the menus in the settings. None for those that are always the same.
    pub scene: Option<Scene>,
    levels: Vec<Level>,
    pub win: Option<WinMenu>,
    /// List and entry the mouse is at. It opens what is beside it after a moment.
    over: Option<(usize, usize)>,
    /// Where the mouse was when a key was pressed. Lists that open there do not count as pointing at them.
    still: Option<Point<Pixels>>,
}

/// Until the list beside an entry opens by itself.
const OPEN_AFTER: Duration = Duration::from_millis(180);

/// What lies beside a command.
fn beside(id: &str) -> Option<On> {
    Some(match id {
        "open-with" => On::OpenWith,
        "collect" => On::Collect,
        "view" => On::View,
        "sort" => On::Sort,
        "more" => On::More,
        _ if id.starts_with("space:") => On::Space(id[6..].parse().ok()?),
        _ => return id.strip_prefix("group:").and_then(|g| g.parse().ok()).map(On::Group).or_else(|| id.starts_with("winsub:").then_some(On::Win)),
    })
}

/// What a click on an entry does although there is a list beside it.
fn at_once(id: &str) -> bool {
    id.starts_with("space:")
}

impl Main {
    pub(super) fn open_context(&mut self, on: On, rels: Vec<String>, at: Point<Pixels>, window: &mut Window, cx: &mut Context<Self>) {
        if self.open.is_none() || !self.loaded || !self.dialogs.is_empty() {
            return;
        }
        let since = Instant::now();
        self.close_quick(cx);
        self.finish_rename(false, cx);
        self.close_finder(cx);
        self.menu = Menu::None;
        window.focus(&self.focus, cx);
        let folder = match on {
            On::Tree => rels[0].clone(),
            _ => self.tabs.cur().p.folder.clone(),
        };
        let mut c = ContextMenu { ask: Ask { at, on, rels, folder }, scene: None, levels: vec![], win: None, over: None, still: None };
        let rows = match self.fixed_rows(on, &c.ask.rels) {
            Some(r) => r,
            None => {
                let kinds = self.kinds_of(&c.ask.rels);
                c.scene = self.scene(on, &c.ask.rels, &kinds);
                self.main_rows(&c, &kinds)
            }
        };
        // Those of Windows' entries that are in the first list may be missing here.
        if rows.iter().any(|r| r.id.starts_with(WIN)) {
            self.need_windows(&mut c, window, cx);
        }
        c.levels.push(Level::new(on, rows, 0));
        self.context = Some(c);
        window.on_next_frame(move |w, _| w.on_next_frame(move |_, _| log(|| format!("menu shown after {:.1} ms", since.elapsed().as_secs_f64() * 1e3))));
        cx.notify();
    }

    fn kinds_of(&self, rels: &[String]) -> Vec<(Kind, String)> {
        // A registered folder is not in any list, being the top of its own.
        rels.iter().filter_map(|r| self.entry(r).map(|e| (e.kind, e.ext().to_string())).or_else(|| self.is_root(r).then(|| (Kind::Dir, String::new())))).collect()
    }

    /// Where several fit, the first counts: the side bar, the empty area, several things, outside of the project, a search.
    fn scene(&self, on: On, rels: &[String], kinds: &[(Kind, String)]) -> Option<Scene> {
        let v = self.tabs.cur();
        Some(match on {
            On::Tree if outside(&rels[0]) => Scene::Outside,
            On::Tree | On::Favorite | On::Tag | On::Coll => Scene::Side,
            On::Blank => Scene::Blank,
            On::Items if rels.len() > 1 && v.lone_set().is_none() => Scene::Many,
            On::Items if rels.first().is_some_and(|r| outside(r)) => Scene::Outside,
            On::Items if v.searching() || v.looks_below() => Scene::Found,
            On::Items if kinds.first().is_some_and(|k| k.0 == Kind::Dir) => Scene::Folder,
            On::Items => Scene::File,
            _ => return None,
        })
    }

    /// The menu itself.
    fn main_rows(&self, c: &ContextMenu, kinds: &[(Kind, String)]) -> Vec<Row> {
        let (on, rels) = (c.ask.on, &c.ask.rels);
        let one = rels.first().map_or("", String::as_str);
        let make = |ids: Vec<String>| ids.into_iter().map(|id| self.command_row(id, c)).collect::<Vec<_>>();
        let mut rows: Vec<Row> = vec![];
        let ids = if let Some(scene) = c.scene {
            let set = self.menu_set.set(scene);
            rows.extend(set.icons.iter().filter_map(|id| {
                let r = self.command_row(id.clone(), c);
                Some(Row { icon: Some(icon_of(id)?), sub: false, off: r.off || !self.offered(id, on, rels, kinds), ..r })
            }));
            let list: Vec<String> = set.items.iter().enumerate().map(|(n, i)| match i {
                Item::One(i) => i.clone(),
                Item::Group { .. } => format!("group:{n}"),
            }).collect();
            shown(&list, |id| match id.strip_prefix("group:").and_then(|g| g.parse().ok()) {
                Some(g) => matches!(set.items.get::<usize>(g), Some(Item::Group { items, .. }) if items.iter().any(|i| i != LINE && self.offered(i, on, rels, kinds))),
                None => self.offered(id, on, rels, kinds),
            })
        } else {
            shown(&self.menu_set.shelf, |id| self.offered(id, on, rels, kinds))
        };
        let first: &[&str] = match on {
            On::Shelf(_) if !kinds.is_empty() && kinds[0].0 != Kind::Dir && self.can_link(one) && !(outside(one) && is_program(one)) => &["goto", "label", "bar-here", "gap-here", "unshelve"],
            On::Shelf(_) => &["label", "bar-here", "gap-here", "unshelve"],
            On::Items if self.own_coll().is_some() => &["uncollect"],
            On::Coll if self.is_rule(&format!("{COLL}{one}")) => &["coll-rule"],
            On::Coll if self.lost_in(one) > 0 => &["coll-lost"],
            _ => &[],
        };
        let mut ids: Vec<String> = ids;
        let first: Vec<&str> = first.iter().copied().chain((on == On::Items && self.set_in_menu().is_some()).then_some("fold-set")).collect();
        if !first.is_empty() {
            let line = (!ids.is_empty()).then(|| LINE.to_string());
            ids.splice(0..0, first.iter().map(|x| x.to_string()).chain(line));
        }
        // Only so that an emptied menu can be filled again.
        if ids.is_empty() && rows.is_empty() {
            ids.push("edit".into());
        }
        rows.extend(make(ids));
        rows
    }

    fn command_row(&self, id: String, c: &ContextMenu) -> Row {
        let Ask { on, rels, folder, .. } = &c.ask;
        let on = *on;
        let one = rels.first().map_or("", String::as_str);
        let in_coll = coll_of(folder).is_some() && on == On::Items;
        let mut name: String = match id.as_str() {
            "edit" => "メニューを編集…".into(),
            "goto" if matches!(on, On::Shelf(_)) => "置いてあるフォルダを開く".into(),
            "label" if matches!(on, On::Shelf(_)) => "シェルフの表示名を変更".into(),
            "bar-here" => BAR_HERE.into(),
            "fold-set" => if self.set_in_menu() == Some(true) { words::FOLD } else { words::UNFOLD }.into(),
            "gap-here" => GAP_HERE.into(),
            "favorite" if self.all_favorite(on, rels, folder) => "お気に入りから外す".into(),
            "favorite" if matches!(on, On::Shelf(_)) => "お気に入りに追加／外す".into(),
            "collect" if c.scene.is_none() => format!("{}…", self.menu_set.label(&id)),
            "unpack" if rels.len() > 1 && c.scene.is_some() => "それぞれのフォルダに解凍".into(),
            "unshelve" => "シェルフから外す".into(),
            "uncollect" => "コレクションから外す".into(),
            "coll-rule" => "条件を編集…".into(),
            "coll-lost" => format!("見つからない {} 件を外す", self.lost_in(one)),
            "delete" if in_coll => format!("ファイルを{}", self.menu_set.label(&id)),
            _ => match id.strip_prefix("group:").and_then(|g| self.menu_set.set(c.scene?).items.get(g.parse::<usize>().ok()?)) {
                Some(Item::Group { group, .. }) => group.clone(),
                _ => self.menu_set.label(&id),
            },
        };
        let key = match id.as_str() {
            "label" | "name" | "tag-name" => self.set.keys.of("rename"),
            "unfavorite" | "unshelve" | "uncollect" | "drop" => "Delete",
            "delete" if in_coll => "",
            "find-here" if on == On::Blank => self.set.keys.of("search-below"),
            // These keys mean the files, not what is on the shelf or in the side bar.
            id if crate::keys::command(id).is_some() && !matches!(on, On::Items | On::Blank) => "",
            "sort" => "",
            id if crate::keys::command(id).is_some() => self.set.keys.of(id),
            id => crate::menu::fixed_key(id),
        }.to_string();
        let mut off = false;
        match id.as_str() {
            "undo" | "redo" => match self.undo_title(id == "redo") {
                Some(t) => name = format!("{name}（{t}）"),
                None => off = true,
            },
            "paste" => off = !files::can_paste(),
            "copy-var" if rels.iter().any(|r| outside(r)) || rels.is_empty() && outside(folder) => {
                name += "（プロジェクトの外では使えません）";
                off = true;
            }
            "to-copy" | "to-move" => off = self.other_folder().is_none_or(|to| id == "to-move" && rels.iter().all(|r| parent(r) == to)),
            _ => {
                if self.menu_set.tool(&id).is_some_and(|t| !t.path().is_file()) {
                    name += "（プログラムが見つかりません）";
                    off = true;
                }
                if let Some((verb, names)) = win_parts(&id) {
                    let w = c.win.as_ref();
                    off = w.is_some_and(|w| w.failed.is_some() || w.offers(verb, names) == Some(false));
                }
            }
        }
        let sub = c.scene.is_some() && beside(&id).is_some();
        Row { off, sub, ..row(id, name, key, None) }
    }

    /// Whether the command would take it out.
    fn all_favorite(&self, on: On, rels: &[String], folder: &str) -> bool {
        match on {
            On::Blank => self.marks.is_favorite(folder),
            On::Items | On::Tree => !rels.is_empty() && rels.iter().all(|r| self.marks.is_favorite(r)),
            _ => false,
        }
    }

    /// What the list beside an entry holds. Nothing for what Windows has not told yet.
    fn rows_beside(&self, c: &ContextMenu, on: On, win: &[usize]) -> Vec<Row> {
        let Some(scene) = c.scene else { return self.fixed_rows(on, &c.ask.rels).unwrap_or_default() };
        let set = self.menu_set.set(scene);
        let own = |ids: &[String]| {
            let kinds = self.kinds_of(&c.ask.rels);
            shown(ids, |id| self.offered(id, c.ask.on, &c.ask.rels, &kinds)).into_iter().map(|id| self.command_row(id, c)).collect::<Vec<_>>()
        };
        match on {
            On::Group(g) => if let Some(Item::Group { items, .. }) = set.items.get(g) { own(items) } else { vec![] },
            On::More => {
                let mut v = own(&set.more);
                if !v.is_empty() {
                    v.push(line());
                }
                v.extend(self.win_rows(c, scene, &[]));
                v.extend([line(), row("windows", self.menu_set.label("windows"), "", None)]);
                v
            }
            On::Win => self.win_rows(c, scene, win),
            _ => {
                let mut v = self.fixed_rows(on, &c.ask.rels).unwrap_or_default();
                // The entry beside it says the same.
                if v.first().is_some_and(|r| r.id == SAY) {
                    v.remove(0);
                }
                v
            }
        }
    }

    fn win_rows(&self, c: &ContextMenu, scene: Scene, at: &[usize]) -> Vec<Row> {
        let text = |s: &str| vec![off_unless(false, row("wait", s, "", None))];
        let Some(w) = &c.win else { return text("読み込んでいます…") };
        let Some(rows) = w.rows(at) else {
            return text(&w.failed.as_ref().map_or("Windows の項目を読み込んでいます…".to_string(), |e| format!("Windows の項目を出せません: {e}")));
        };
        let v = wanted(rows, at.is_empty());
        if v.is_empty() {
            return text("（項目はありません）");
        }
        v.into_iter().map(|i| {
            let Some(i) = i else { return line() };
            let r = &rows[i];
            let pin = (!r.sub).then(|| w.entry(&[at, &[i]].concat())).flatten().map(|e| self.menu_set.set(scene).has(&e));
            Row { off: r.off, sub: r.sub, pin, ..row(format!("{}:{i}", if r.sub { "winsub" } else { "winrow" }), r.name.clone(), "", r.tick.then_some(true)) }
        }).collect()
    }

    fn need_windows(&mut self, c: &mut ContextMenu, window: &Window, cx: &mut Context<Self>) {
        if c.win.is_none() {
            if let Some(a) = self.menu_ask(&c.ask, window) {
                c.win = Some(self.call_windows(a, cx));
            }
        }
    }

    /// `at` in the window.
    fn menu_ask(&self, a: &Ask, window: &Window) -> Option<MenuAsk> {
        let o = self.open.as_ref()?;
        let k = window.scale_factor();
        let (x, y) = win::to_screen(self.hwnd, f32::from(a.at.x) * k, f32::from(a.at.y) * k);
        let rels: Vec<String> = if a.on == On::Blank { vec![] } else { a.rels.iter().map(|r| real(r).to_string()).collect() };
        Some(MenuAsk { x, y, folder: o.project.abs(&a.folder), paths: rels.iter().map(|r| o.project.abs(r)).collect(), more: window.modifiers().shift })
    }

    /// Opens the list beside entry `i` of list `n`, in place of others there. Whether there is one.
    fn open_beside(&mut self, n: usize, i: usize, window: &mut Window, cx: &mut Context<Self>) -> bool {
        let Some(mut c) = self.context.take() else { return false };
        let on = c.levels.get(n).and_then(|l| l.rows.get(i)).filter(|r| r.sub && !r.off).and_then(|r| Some((beside(&r.id)?, r.id.clone())));
        let Some((on, id)) = on else {
            self.context = Some(c);
            return false;
        };
        if c.levels.get(n + 1).is_none_or(|l| l.from != i) {
            c.levels.truncate(n + 1);
            let mut win = vec![];
            match on {
                On::OpenWith => {
                    let one = real(&c.ask.rels[0]).to_string();
                    self.find_apps(&one, cx);
                }
                On::More => self.need_windows(&mut c, window, cx),
                On::Win => {
                    win = c.levels[n].win.clone();
                    win.extend(id.strip_prefix("winsub:").and_then(|x| x.parse::<usize>().ok()));
                    if let Some(w) = &mut c.win {
                        self.open_windows(w, win.clone(), cx);
                    }
                }
                _ => {}
            }
            let rows = self.rows_beside(&c, on, &win);
            c.levels.push(Level { win, ..Level::new(on, rows, i) });
        }
        c.levels[n].hot = Some(i);
        self.context = Some(c);
        cx.notify();
        true
    }

    /// The mouse came to an entry, or left it.
    fn over_row(&mut self, n: usize, i: usize, on: bool, window: &mut Window, cx: &mut Context<Self>) {
        let Some(c) = &mut self.context else { return };
        if !on {
            c.over = c.over.filter(|o| *o != (n, i));
            return;
        }
        if c.still == Some(window.mouse_position()) {
            return;
        }
        (c.over, c.still) = (Some((n, i)), None);
        // Nothing to open and nothing to close.
        if c.levels.len() == n + 1 && !c.levels[n].rows.get(i).is_some_and(|r| r.sub) {
            return;
        }
        cx.spawn_in(window, async move |this, cx| {
            cx.background_executor().timer(OPEN_AFTER).await;
            let _ = this.update_in(cx, |m, w, cx| {
                if m.context.as_ref().is_some_and(|c| c.over == Some((n, i))) && !m.open_beside(n, i, w, cx) {
                    if let Some(c) = &mut m.context {
                        c.levels.truncate(n + 1);
                    }
                    cx.notify();
                }
            });
        })
        .detach();
    }

    /// Whether a command makes sense for this.
    fn offered(&self, id: &str, on: On, rels: &[String], kinds: &[(Kind, String)]) -> bool {
        let (one, blank) = (rels.len() == 1, on == On::Blank);
        let first = rels.first().map_or("", String::as_str);
        // One thing, too, though there are many files in it.
        let lone = on == On::Items && self.tabs.cur().lone_set().is_some();
        match on {
            On::Tag => return ["tag-filter", "tag-name"].contains(&id),
            // Those that are always there cannot be changed.
            On::Coll => return ["name", "drop"].contains(&id) && first.parse::<u64>().is_ok(),
            _ => {}
        }
        let dir = one && (first.is_empty() || kinds.first().is_some_and(|k| k.0 == Kind::Dir));
        // The project's own folder stays where it is, and so does a favourite whose file is gone.
        let movable = !rels.is_empty() && kinds.len() == rels.len() && !rels.iter().any(|r| r.is_empty());
        // Short cuts are not the thing itself, and a registered folder keeps its place.
        let link = matches!(on, On::Favorite | On::Shelf(_));
        let root = on == On::Tree && self.is_root(first);
        let out = rels.iter().any(|r| outside(r));
        let mine = movable && !out;
        let folder = &self.tabs.cur().p.folder;
        let real_folder = coll_of(folder).is_none();
        if blank && !real_folder {
            return ["undo", "redo", "view", "sort", "refresh", "select-all"].contains(&id);
        }
        if let (On::Shelf(_), [p]) = (on, rels) {
            if p == ROOT {
                return ["open", "open-tab", "paste", "copy-path", "copy-var", "windows", "reveal"].contains(&id);
            }
            if outside(p) && is_program(p) {
                return ["open", "copy-path", "windows", "reveal"].contains(&id);
            }
        }
        // Its folder is registered no longer: only what needs no place in the app.
        if link && outside(first) && self.external.root_of(first).is_none() {
            return match id {
                "open" | "copy-path" => true,
                "unfavorite" | "label" => on == On::Favorite,
                "windows" => movable && matches!(on, On::Shelf(_)),
                "open-with" => movable && !dir,
                "pack" => movable && kinds.iter().all(|k| k.0 == Kind::Image),
                "copy" | "reveal" => movable,
                _ => false,
            };
        }
        // The folder on screen, where there is nothing else.
        let here = blank && !folder.is_empty();
        let linked = movable && rels.iter().all(|r| self.can_link(r));
        match id {
            "open" => one && (dir || movable) || on == On::Items && kinds.iter().any(|k| k.0 != Kind::Dir),
            "open-tab" | "open-split" => dir,
            "open-with" => one && !dir && movable,
            "pack" => movable && !kinds.is_empty() && kinds.iter().all(|k| k.0 == Kind::Image),
            "goto" | "goto-tab" => (one || lone) && movable && (on == On::Items && self.tabs.cur().flat() || on == On::Favorite && !dir),
            "quick" => on == On::Items && (one || lone) && !dir,
            "cut" | "delete" => movable && !link && !root,
            "copy" | "zip" => movable,
            "paste" => blank || dir || on == On::Items && one && real_folder,
            "copy-path" => true,
            "copy-var" => !out && !(blank && outside(folder)),
            "rename" => movable && (one || lone) && !link && !root,
            "new-folder" => blank || dir && matches!(on, On::Tree | On::Items),
            "unpack" | "unpack-here" => movable && !dir && rels.iter().zip(kinds).all(|(r, k)| k.0 != Kind::Dir && is_archive(r.as_ref())),
            "tag" => mine && on == On::Items,
            "favorite" => linked && on != On::Favorite || here,
            "unfavorite" | "label" => on == On::Favorite,
            // From elsewhere only programs can be put there.
            "shelf" => (linked || on == On::Items && movable && rels.iter().all(|r| outside(r) && is_program(r)) || on == On::Tree && first.is_empty()) && !matches!(on, On::Shelf(_)) || here,
            "collect" => mine && kinds.iter().any(|k| k.0 != Kind::Dir),
            "color" => mine && kinds.iter().all(|k| k.0 == Kind::Dir) && on != On::Favorite,
            "to-copy" => movable && !link && self.tabs.tab().panes.len() > 1,
            "to-move" => movable && !link && !root && self.tabs.tab().panes.len() > 1,
            "into-new" => movable && !link && !root && on == On::Items,
            "into-project" => movable && !link && rels.iter().all(|r| outside(r)),
            "find-here" => blank || dir && !matches!(on, On::Shelf(_)),
            "reveal" => blank || dir || movable && (one || on == On::Items),
            "terminal" => blank || one && (dir || movable) && !matches!(on, On::Shelf(_)),
            "properties" | "more" => (blank || dir || movable) && !matches!(on, On::Shelf(_)),
            "drop-root" => root,
            "undo" | "redo" => true,
            "view" | "sort" | "refresh" | "select-all" => blank,
            "windows" => matches!(on, On::Shelf(_)),
            _ if id.starts_with(WIN) => blank || dir || movable,
            _ => self.menu_set.tool(id).is_some_and(|t| t.fits(&kinds.iter().map(|k| (k.0, k.1.as_str())).collect::<Vec<_>>())),
        }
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
            On::View => {
                let key = |id: &str| self.set.keys.of(id).to_string();
                let tile = v.p.view == ViewMode::Tile;
                vec![
                    row("tiles", "タイル", key("tiles"), Some(tile)), row("list", "リスト", key("list"), Some(!tile)), line(),
                    off(tile, row("larger", "サムネイルを大きく", key("larger"), None)), off(tile, row("smaller", "サムネイルを小さく", key("smaller"), None)), line(),
                    row("filters", "フィルタを表示", key("filters"), Some(v.filters_open)),
                ]
            }
            On::Path => vec![row("full-paths", "絶対パスを表示", "", Some(self.prefs.full_paths)), row("copy-path", "パスをコピー", "", Some(false)), off(!outside(folder) && coll_of(folder).is_none(), row("copy-var", "変数つきパスをコピー", "", Some(false))), off(coll_of(folder).is_none(), row("shelf-here", "このフォルダをシェルフに追加", "", Some(false)))],
            On::ShelfTab => [row("name", "名前を変更", rename.clone(), None), row("shelf-close", "閉じる（保存は残ります）", "中クリック", None), line()].into_iter()
                .chain(self.part_rows()).chain([line(), row("shelf-new", "新しいシェルフを作る", "", None), line(), row("drop", "削除…", "", None)]).collect(),
            On::Tab => {
                let tab = one.parse().ok().and_then(|id: usize| self.tabs.list.iter().find(|t| t.id == id));
                let (pinned, two) = tab.map_or((false, false), |t| (t.pinned, t.panes.len() > 1));
                let mut v = vec![row("tab-pin", if pinned { "固定を外す" } else { "タブを固定" }, "", None), row("tab-save", "このタブを保存…", "", None)];
                if two {
                    v.push(row("apart", "別々のタブに分ける", self.set.keys.of("apart").to_string(), None));
                }
                v.extend([line(), off(!pinned, row("tab-close", "閉じる", self.set.keys.of("close-tab").to_string(), None))]);
                v
            }
            On::Spaces => {
                let saved = |one: bool| {
                    let v: Vec<_> = self.spaces.list.iter().filter(|x| x.one == one).map(|x| Row { sub: true, ..row(format!("space:{}", x.id), x.name.clone(), "", None) }).collect();
                    if v.is_empty() { vec![say("　まだありません")] } else { v }
                };
                let mut v = vec![say("ワークスペース（タブ全体の組み合わせ）")];
                v.extend(saved(false));
                v.extend([row("space-save", "いまのタブ全体を保存…", "", None), off(self.tabs_before.is_some(), row("space-back", "開く前のタブに戻す", "", None)), line(), say("保存したタブ")]);
                v.extend(saved(true));
                v.push(row("tab-save", "いまのタブを保存…", "", None));
                v
            }
            On::Space(id) => {
                let one = self.spaces.get(id).is_some_and(|x| x.one);
                vec![
                    row(format!("space-open:{id}"), if one { "新しいタブで開く" } else { "開く（いまのタブと入れ替え）" }, "", None),
                    row(format!("space-over:{id}"), if one { "いまのタブで上書き" } else { "いまのタブ全体で上書き" }, "", None),
                    row(format!("space-name:{id}"), "名前を変更…", "", None),
                    line(),
                    row(format!("space-drop:{id}"), "削除", "", None),
                ]
            }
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
                off(coll_of(folder).is_none(), row("shelf-here", "開いているフォルダを追加", "", None)),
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
            On::CollAdd => vec![
                off(!v.selected.is_empty(), row("coll-with", "選択中のファイルで作る", "", None)),
                row("coll-new", "空のコレクションを作る", "", None),
                row("coll-auto", "オートコレクションを作る…", "", None),
                off(v.narrowed(), row("save-rule", if v.searching() || !v.narrowed() { "いまの検索をオートコレクションに" } else { "いまのフィルタをオートコレクションに" }, "", None)),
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
            On::Chip | On::UeChip => vec![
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
        let Some(l) = self.context.as_mut().and_then(|c| c.levels.last_mut()) else { return };
        let n = l.rows.len() as isize;
        let icons = l.rows.iter().take_while(|r| r.icon.is_some()).count() as isize;
        let mut i = l.hot.map_or(if by > 0 { -1 } else { n }, |h| h as isize);
        // The row of icons is one step.
        let mut passed = i >= 0 && i < icons;
        for _ in 0..n {
            i = (i + by).rem_euclid(n);
            if passed && i < icons {
                continue;
            }
            passed = false;
            if l.rows[i as usize].id != LINE && !l.rows[i as usize].off {
                let first = (0..icons).find(|x| !l.rows[*x as usize].off).filter(|_| i < icons);
                l.hot = Some(first.unwrap_or(i) as usize);
                if i >= icons {
                    l.scroll.scroll_to_item((i - icons) as usize + usize::from(icons > 0));
                } else {
                    l.scroll.scroll_to_item(0);
                }
                return;
            }
        }
    }

    pub(super) fn context_key(&mut self, e: &KeyDownEvent, window: &mut Window, cx: &mut Context<Self>) {
        cx.stop_propagation();
        let Some(c) = &mut self.context else { return };
        (c.over, c.still) = (None, Some(window.mouse_position()));
        let n = c.levels.len() - 1;
        let l = &mut c.levels[n];
        let hot = l.hot;
        let icon = hot.is_some_and(|h| l.rows[h].icon.is_some());
        match e.keystroke.key.as_str() {
            "down" => self.context_step(1),
            "up" => self.context_step(-1),
            k @ ("left" | "right") if icon => {
                let icons: Vec<usize> = l.rows.iter().enumerate().filter(|(_, r)| r.icon.is_some() && !r.off).map(|x| x.0).collect();
                let at = icons.iter().position(|i| Some(*i) == hot).unwrap_or(0) + if k == "left" { icons.len() - 1 } else { 1 };
                l.hot = Some(icons[at % icons.len()]);
            }
            k @ ("enter" | "space" | "right") if hot.is_some_and(|h| l.rows[h].sub && (k == "right" || !at_once(&l.rows[h].id))) => {
                // While something is still to come, the first entry is not known.
                if self.open_beside(n, hot.unwrap(), window, cx) && !self.context.as_ref().is_some_and(|c| c.levels.last().unwrap().rows.iter().any(|r| r.id == "wait")) {
                    self.context_step(1);
                }
            }
            "enter" | "space" => {
                if let Some(h) = hot {
                    self.choose(h, window, cx);
                }
            }
            "left" | "escape" if n > 0 => drop(c.levels.pop()),
            "escape" | "menu" => self.context = None,
            // Moves the column that the keyboard is at.
            "left" | "right" => {
                let id = Some(l).filter(|l| l.on == On::Columns).and_then(|l| l.rows.get(l.hot?)).and_then(|r| r.id.strip_prefix("column:")).map(str::to_string);
                if let Some(id) = id {
                    self.nudge_column(&id, if e.keystroke.key == "left" { -1 } else { 1 }, cx);
                }
            }
            "p" => {
                if let Some(h) = hot {
                    self.pin(n, h, cx);
                }
            }
            _ => {}
        }
        cx.notify();
    }

    /// An entry of the last list.
    pub(super) fn choose(&mut self, row: usize, window: &mut Window, cx: &mut Context<Self>) {
        let Some(n) = self.context.as_ref().map(|c| c.levels.len() - 1) else { return };
        self.choose_in(n, row, window, cx);
    }

    fn choose_in(&mut self, n: usize, row: usize, window: &mut Window, cx: &mut Context<Self>) {
        let now = self.context.as_ref().and_then(|c| c.levels.get(n)?.rows.get(row)).is_some_and(|r| at_once(&r.id));
        if !now && self.open_beside(n, row, window, cx) {
            return;
        }
        let Some(mut c) = self.context.take_if(|c| c.levels.get(n).and_then(|l| l.rows.get(row)).is_some_and(|r| r.id != LINE && !r.off)) else { return };
        cx.notify();
        let (id, on) = (c.levels[n].rows[row].id.clone(), c.levels[n].on);
        if let Some(i) = id.strip_prefix("winrow:").and_then(|i| i.parse::<usize>().ok()) {
            let at = [c.levels[n].win.clone(), vec![i]].concat();
            if let Some(w) = c.win.take() {
                self.run_windows(w, WinAsk::Run(at), cx);
            }
            return;
        }
        if let Some((verb, names)) = win_parts(&id) {
            self.need_windows(&mut c, window, cx);
            if let Some(w) = c.win.take() {
                self.run_windows(w, WinAsk::Find(verb.into(), names.split(crate::menu::STEP).map(str::to_string).collect()), cx);
            }
            return;
        }
        let mut ask = c.ask.clone();
        if !matches!(on, On::Group(_) | On::More | On::Win) {
            ask.on = on;
        }
        if id == "edit" {
            return self.edit_menus(c.scene.unwrap_or(Scene::File), window, cx);
        }
        self.command(&id, &ask, window, cx);
        // Where several things are switched on and off, the menu stays.
        if matches!(on, On::Side | On::Offers | On::Columns | On::Saved) && !["filter-new", "column-width", "shelf-new"].contains(&id.as_str()) {
            c.levels[n].rows = self.fixed_rows(on, &c.ask.rels).unwrap_or_default();
            c.levels[n].hot = Some(row);
            self.context = Some(c);
        }
    }

    /// Puts an entry of Windows into the first list, or takes it out of the menu.
    fn pin(&mut self, n: usize, row: usize, cx: &mut Context<Self>) {
        let Some(c) = &self.context else { return };
        let l = &c.levels[n];
        let (Some(i), Some(w), Some(scene)) = (l.rows[row].id.strip_prefix("winrow:").and_then(|i| i.parse::<usize>().ok()), &c.win, c.scene) else { return };
        let Some(e) = w.entry(&[l.win.clone(), vec![i]].concat()) else { return };
        let on = self.menu_set.set(scene).has(&e);
        let name = self.menu_set.label(&e);
        self.menu_changed(|m| m.pin(scene, &e, !on), cx);
        self.note = Some(if on { format!("「{name}」を1段目から外しました") } else { format!("「{name}」を1段目に固定しました（{}のメニュー）", scene.title()) });
        self.refresh_context();
        cx.notify();
    }

    pub(super) fn context_is(&self, on: On, rel: &str) -> bool {
        self.context.as_ref().is_some_and(|c| c.levels.iter().any(|l| l.on == on) && c.ask.rels.first().is_some_and(|r| real(r) == rel))
    }

    /// What the rows are made of has changed.
    pub(super) fn refresh_context(&mut self) {
        let Some(mut c) = self.context.take() else { return };
        for n in 0..c.levels.len() {
            let on = c.levels[n].on;
            let rows = match (n, c.scene) {
                (0, None) => self.fixed_rows(on, &c.ask.rels),
                (0, _) => Some(self.main_rows(&c, &self.kinds_of(&c.ask.rels))),
                _ => Some(self.rows_beside(&c, on, &c.levels[n].win)),
            };
            let Some(rows) = rows else { continue };
            // The keyboard stays at the row it was at, and what is open beside one, too.
            let near = |i: usize| c.levels[n].rows.get(i).and_then(|o| rows.iter().position(|r| r.id == o.id));
            let hot = c.levels[n].hot.and_then(near).or(c.levels[n].hot.and_then(|_| rows.iter().position(|r| r.id != LINE && r.id != SAY && !r.off)));
            if let Some(from) = c.levels.get(n + 1).map(|l| near(l.from)) {
                match from {
                    Some(f) => c.levels[n + 1].from = f,
                    None => c.levels.truncate(n + 1),
                }
            }
            (c.levels[n].rows, c.levels[n].hot) = (rows, hot);
            if c.levels.len() == n + 1 {
                break;
            }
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

    fn command(&mut self, id: &str, c: &Ask, window: &mut Window, cx: &mut Context<Self>) {
        let own = c.rels.first().cloned().unwrap_or_default();
        let one = real(&own).to_string();
        let rels: Vec<String> = c.rels.iter().map(|r| real(r).to_string()).collect();
        let dir = one.is_empty() || self.is_root(&one) || self.entry(&one).is_some_and(|e| e.kind == Kind::Dir);
        let number = one.parse::<u64>().unwrap_or(0);
        if let Some((what, x)) = id.split_once(':').filter(|x| x.0 != "tool") {
            match what {
                "column" => self.turn_column(x, cx),
                "space" | "space-open" => self.open_space(x.parse().unwrap_or(0), cx),
                "space-over" => self.overwrite_space(x.parse().unwrap_or(0), cx),
                "space-name" => self.ask_name(super::spaces::Naming::Old(x.parse().unwrap_or(0)), window, cx),
                "space-drop" => self.drop_space(x.parse().unwrap_or(0), cx),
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
                "section" => {
                    if let Some(sec) = Section::ALL.into_iter().find(|s| s.key() == x) {
                        self.toggle_section(sec, cx);
                    }
                }
                _ => self.offer(&c.folder, x, cx),
            }
            return;
        }
        let lone = self.tabs.cur().lone_set().filter(|_| c.on == On::Items).map(|x| x.entry.rel.clone());
        match id {
            "open" if self.trouble(&one).is_some() && matches!(c.on, On::Favorite | On::Shelf(_)) => match c.on {
                On::Shelf(t) => self.open_shelved(t, one, window, cx),
                _ => self.open_favorite(one, window, cx),
            },
            "open" if dir => self.open_place(one, cx),
            "open" => self.open_files(&rels, false, window, cx),
            "open-split" => self.open_beside_pane(one, cx),
            "goto-tab" => {
                let one = lone.unwrap_or(one);
                self.open_tab(parent(&one).to_string(), cx);
                self.show_in_folder(one, window, cx);
            }
            "find-here" => {
                if c.on != On::Blank {
                    self.open_place(one, cx);
                }
                self.search_in(Scope::Below, window, cx);
            }
            "tag" => self.focus_tags(window, cx),
            "to-copy" | "to-move" => self.to_other(&rels, id == "to-copy", cx),
            "into-new" => self.into_new(&rels, cx),
            "into-project" => self.into_project(&rels, cx),
            "terminal" => {
                if let Some(o) = &self.open {
                    let at = if c.on == On::Blank { o.project.abs(&c.folder) } else if dir { o.project.abs(&one) } else { o.project.abs(parent(&one)) };
                    self.error = crate::launch::terminal(&at).err().or(self.error.take());
                }
            }
            "properties" => self.properties(if c.on == On::Blank { &[] } else { &rels }, &c.folder, c.at, window, cx),
            "drop-root" => self.drop_root(&one, cx),
            "fold-set" => self.turn_sets_chosen(cx),
            "refresh" | "tiles" | "list" | "larger" | "smaller" | "filters" => self.run(id, window, cx),
            "open-with" => {
                self.find_apps(&one, cx);
                self.open_context(On::OpenWith, vec![one], c.at, window, cx);
            }
            "pack" => self.pack_rels(c.rels.clone(), cx),
            "with-ask" => self.launch(&one, How::Ask, cx),
            "goto" => self.show_in_folder(lone.unwrap_or(one), window, cx),
            "open-tab" => self.open_tab(one, cx),
            "quick" => self.open_quick(false, cx),
            "cut" | "copy" => self.copy_files(&c.rels, id == "cut", cx),
            "paste" => self.paste(if c.on == On::Blank || !dir { &c.folder } else { &one }, cx),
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
            "rename" => self.start_rename(if c.on == On::Tree { files::TREE } else { self.tabs.cur().id }, lone.unwrap_or(one), window, cx),
            "delete" if c.on == On::Items => self.ask_delete(&c.rels, window, cx),
            "delete" => self.delete(&c.rels, cx),
            "new-folder" => self.new_folder(if c.on == On::Items { &one } else { &c.folder }, cx),
            "zip" => self.zip(&c.rels, cx),
            "unpack" | "unpack-here" => self.unpack(&c.rels, id == "unpack-here", cx),
            "unfavorite" => self.unfavorite(&one, cx),
            "favorite" if c.on == On::Blank => self.toggle_folder_favorite(cx),
            "favorite" => self.toggle_favorite_of(&c.rels, cx),
            "shelf" if c.on == On::Blank => self.add_to_shelf(&[c.folder.clone()], None, usize::MAX, cx),
            "shelf" => self.add_to_shelf(&rels, None, usize::MAX, cx),
            "collect" => self.open_context(On::Collect, c.rels.clone(), c.at, window, cx),
            "color" => self.open_picker(super::picker::For::Folders(c.rels.clone()), c.at, window, cx),
            "label" => self.start_naming(if let On::Shelf(t) = c.on { SideRow::ShelfItem(t, own) } else { SideRow::Favorite(one) }, window, cx),
            "name" => self.start_naming(if c.on == On::Coll { SideRow::Coll(one) } else { SideRow::ShelfTab(number) }, window, cx),
            "drop" if c.on == On::Coll => self.delete_coll(&one, cx),
            "drop" => self.ask_drop_shelf(number, window, cx),
            "shelf-close" => self.close_shelf(self.part(), number, cx),
            "tab-pin" => self.turn_pin(number as usize, cx),
            "tab-close" => self.close_one(number as usize, cx),
            "tab-save" => self.ask_name(super::spaces::Naming::Tab(if c.on == On::Tab { number as usize } else { self.tabs.tab().id }), window, cx),
            "space-save" => self.ask_name(super::spaces::Naming::Space, window, cx),
            "space-back" => self.tabs_back(cx),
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
            "uncollect" => {
                if let Some(i) = self.own_coll() {
                    self.uncollect(i, &c.rels, cx);
                }
            }
            "coll-lost" => self.uncollect_lost(number, cx),
            "coll-auto" => self.open_rule(None, window, cx),
            "coll-rule" => self.open_rule(Some(number), window, cx),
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
            "filter-new" => self.open_form(0, false, window, cx),
            "filter-edit" => self.open_form(number, c.on == On::UeChip, window, cx),
            "filter-copy" => self.copy_filter(number, c.on == On::UeChip, cx),
            "filter-left" | "filter-right" => self.move_filter(number, if id == "filter-left" { -1 } else { 1 }, c.on == On::UeChip, cx),
            "filter-drop" => self.delete_filter(number, c.on == On::UeChip, cx),
            "tag-name" => self.start_naming(SideRow::Tag(one), window, cx),
            "tag-filter" => self.toggle_tag_filter(&one, cx),
            "full-paths" => {
                self.prefs.full_paths = !self.prefs.full_paths;
                cx.notify();
            }
            "reveal" if rels.len() > 1 => self.reveal_all(&rels, cx),
            "reveal" => {
                if let Some(o) = &self.open {
                    cx.reveal_path(&o.project.abs(if c.on == On::Blank { &c.folder } else { &one }));
                }
            }
            "undo" | "redo" => self.undo(id == "redo", cx),
            "select-all" => self.select_all(cx),
            "windows" => self.windows_menu(if c.on == On::Blank { &[] } else { &rels }, &c.folder, c.at, window, cx),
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
        self.context.iter().flat_map(|c| c.levels.last().unwrap().rows.iter().map(|r| (r.id.clone(), !r.off))).collect()
    }

    #[cfg(test)]
    pub(super) fn context_icons(&mut self) -> usize {
        self.context.iter_mut().for_each(|c| c.levels.last_mut().unwrap().hot = None);
        self.context.iter().flat_map(|c| &c.levels.last().unwrap().rows).filter(|r| r.icon.is_some() && !r.off).count()
    }

    pub(super) fn context_menu(&self, window: &Window, cx: &mut Context<Self>) -> Option<AnyElement> {
        let c = self.context.as_ref()?;
        let lists: Vec<_> = (0..c.levels.len()).map(|n| self.context_list(c, n, window, cx)).collect();
        Some(div().children(lists).into_any_element())
    }

    fn context_list(&self, c: &ContextMenu, n: usize, window: &Window, cx: &mut Context<Self>) -> AnyElement {
        let t = th();
        let l = &c.levels[n];
        let wide = match l.on {
            On::ShelfTab | On::ShelfPart | On::Saved => 270.0,
            On::Side | On::Chip | On::UeChip | On::Sort => 210.0,
            On::Spaces | On::Space(_) => 270.0,
            On::Path | On::Tab | On::View => 240.0,
            On::Offers => 330.0,
            _ => 310.0,
        };
        let icons = l.rows.iter().take_while(|r| r.icon.is_some()).count();
        // What has a list open beside it stays marked.
        let open = c.levels.get(n + 1).map(|l| l.from);
        let first = (icons > 0).then(|| {
            div().flex().gap(s(2.0)).px(s(4.0)).pb(s(4.0)).mb(s(4.0)).border_b_1().border_color(rgb(t.raised_edge)).children(l.rows[..icons].iter().enumerate().map(|(i, r)| {
                let hot = l.hot == Some(i);
                let name = if r.key.is_empty() { r.name.clone() } else { format!("{}（{}）", r.name, r.key) };
                div().id(("context-icon", i)).flex_1().h(s(32.0)).flex().items_center().justify_center().rounded(s(t.r_button)).border_1().border_color(rgba(0)).tooltip(tip(name))
                    .when(r.off, |d| d.opacity(0.35))
                    .when(!r.off, |d| d.cursor_pointer().group(LIT).hover(|x| x.bg(rgb(t.hover))).on_click(cx.listener(move |m, _, w, cx| m.choose_in(n, i, w, cx))))
                    .on_hover(cx.listener(move |m, on: &bool, w, cx| m.over_row(n, i, *on, w, cx)))
                    .when(hot, |d| d.bg(rgb(t.hover)).border_color(rgb(t.focus)))
                    .child(icon(r.icon.unwrap(), 16.0, if hot { t.dim_on } else { t.dim }))
            }))
        });
        let rows = l.rows.iter().enumerate().skip(icons).map(|(i, r)| {
            if r.id == SAY {
                return div().px(s(12.0)).py(s(3.0)).text_size(s(t.size_small)).text_color(rgb(if i == 0 { t.heading } else { t.dim })).when(i == 0, |d| d.font_weight(FontWeight::BOLD)).child(r.name.clone()).into_any_element();
            }
            if r.id == LINE {
                return div().h(px(1.0)).mx(s(6.0)).my(s(4.0)).bg(rgb(t.raised_edge)).into_any_element();
            }
            let hot = l.hot == Some(i) || open == Some(i);
            div().id(("context", i)).flex().items_center().gap(s(20.0)).h(s(26.0)).px(s(12.0)).text_size(s(t.size_list)).text_color(rgb(if r.off { t.dim } else { t.item }))
                .when(r.off, |d| d.opacity(0.6))
                .when(!r.off, |d| d.cursor_pointer().group(LIT).hover(|x| x.bg(rgb(t.hover))).on_click(cx.listener(move |m, _, w, cx| m.choose_in(n, i, w, cx))))
                .when(c.scene.is_some() || c.ask.on == On::Spaces, |d| d.on_hover(cx.listener(move |m, on: &bool, w, cx| m.over_row(n, i, *on, w, cx))))
                .when(hot, |d| d.bg(rgb(t.hover)))
                .when_some(r.tick, |d, on| d.gap(s(8.0)).child(div().w(s(14.0)).flex_none().child(if on { "✓" } else { "" })))
                .when_some(r.color, |d, c| d.gap(s(8.0)).child(div().flex_none().size(s(10.0)).rounded(px(2.0)).bg(rgb(c))))
                .child(text(r.name.clone()).flex_1().min_w_0())
                .when(!r.key.is_empty(), |d| d.child(div().flex_none().text_size(s(t.size_small)).quiet(if hot { t.faint_on } else { t.faint }).child(r.key.clone())))
                .when(r.sub, |d| d.child(icon("right", 9.0, if hot { t.dim_on } else { t.dim })))
                .when_some(r.pin.filter(|_| !r.off), |d, on| d.child(
                    div().id(("pin", i)).flex_none().px(s(6.0)).rounded(s(t.r_button)).border_1().border_color(rgb(t.raised_edge)).text_size(s(t.size_small)).text_color(rgb(t.dim_on))
                        .when(!hot && !on, |d| d.invisible().group_hover(LIT, |x| x.visible())).hover(|x| x.bg(rgb(t.selected)))
                        .tooltip(tip(if on { "1段目から外す（P）" } else { "1段目に固定（P）" })).child(if on { "固定中" } else { "固定" })
                        .on_click(cx.listener(move |m, _, _, cx| {
                            cx.stop_propagation();
                            m.pin(n, i, cx);
                        })),
                ))
                .into_any_element()
        });
        let room = window.viewport_size();
        let place = l.place.clone();
        let list = div().id(("context-menu", n)).occlude().w(s(wide).min(room.width - px(12.0))).max_h(room.height - px(12.0)).overflow_y_scroll().track_scroll(&l.scroll).py(s(4.0)).bg(rgb(t.raised)).border_1().border_color(rgb(t.raised_edge)).rounded(s(t.r_band)).shadow_lg()
            .when(n == 0, |d| d.on_mouse_down_out(cx.listener(|m, e: &MouseDownEvent, _, cx| {
                // Not when it is in one of the lists beside it.
                if !m.context.as_ref().is_some_and(|c| c.levels.iter().any(|l| l.place.get().contains(&e.position))) {
                    m.context = None;
                    cx.notify();
                }
            })))
            .children(first).children(rows);
        let list = div().relative().child(list).child(canvas(move |b, _, _| place.set(b), |_, _, _, _| {}).absolute().inset_0());
        let (at, corner) = if n == 0 { (c.ask.at, Anchor::TopLeft) } else {
            let up = &c.levels[n - 1];
            let (b, i) = (up.place.get(), up.rows.iter().take_while(|r| r.icon.is_some()).count());
            let row = up.scroll.bounds_for_item(l.from - i + usize::from(i > 0)).map_or(b.top(), |r| r.top() + up.scroll.offset().y);
            // To the left where there is no room.
            let left = b.right() + s(wide) > room.width && b.left() > s(wide);
            (point(if left { b.left() + px(3.0) } else { b.right() - px(3.0) }, row - s(5.0)), if left { Anchor::TopRight } else { Anchor::TopLeft })
        };
        deferred(anchored().position(at).anchor(corner).snap_to_window_with_margin(px(6.0)).child(list)).with_priority(2 + n).into_any_element()
    }
}

fn parent(rel: &str) -> &str {
    rel.rsplit_once('/').map_or("", |x| x.0)
}
