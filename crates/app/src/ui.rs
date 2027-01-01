//! Main window. This file holds its state and what can be done; the modules below draw it.
mod bars;
mod context;
mod custom;
mod details;
mod dialog;
mod drop;
mod editor;
mod ends;
mod pack;
mod files;
mod find;
mod finder;
mod frame;
mod help;
mod input;
mod light;
mod marks;
mod materials;
mod memory;
mod opening;
mod pane;
mod panel;
mod picker;
mod places;
mod projects;
mod play;
mod model;
mod quick;
mod skins;
mod kits;
mod sets;
mod setup;
mod shelf;
mod rules;
mod sidebar;
mod slides;
mod spaces;
mod splits;
mod stores;
mod tabs;
mod widths;
pub(crate) mod words;
mod winmenu;
mod work;
#[cfg(test)]
mod tests;

use crate::engine::{Engine, Event};
use crate::filter::{self, Filter};
use crate::icons::{LIT, Quiet, icon};
use crate::images::{Images, Loaded, Want};
use crate::listing::{self, Entries, TreeRow};
use crate::theme::{s, shade, th};
use crate::outside::Outside;
use crate::{dragout, log, win};
use frame::Drag;
use crate::settings::Settings;
use crate::shellicon::{self, Icons};
use clio_catalog::{Collections, External, Folders, MyFilters, Shelves, Store, Trail, outside};
use clio_catalog::{Entry, Kind, Layout, Marks, Prefs, Project, Recent, SavedWindow, Scope, ThumbState, ViewMode};
use futures::{FutureExt, StreamExt};
use futures::channel::mpsc::unbounded;
use gpui::prelude::FluentBuilder;
use gpui::*;
use raw_window_handle::{HasWindowHandle, RawWindowHandle};
use std::cell::{Cell, RefCell};
use std::collections::{BTreeSet, HashMap, HashSet, VecDeque};
use std::ops::Range;
use std::path::PathBuf;
use std::rc::Rc;
use std::time::Duration;

/// Limits of the thumbnail slider.
const MIN_TILE: f32 = 96.0;
const MAX_TILE: f32 = 180.0;

#[derive(Clone, Copy, PartialEq)]
enum Menu {
    None,
    Project,
    /// Folders of Unreal, and where its materials come from.
    UeFolders,
    UeSource,
    /// What a channel holds, in a line of the table of the ends of names.
    Ends(u16, u8),
}

struct Open {
    project: Project,
    engine: Engine,
    _events: Task<()>,
}

pub struct Main {
    focus: FocusHandle,
    hwnd: isize,
    open: Option<Open>,
    recent: Recent,
    projects: projects::Projects,
    menu: Menu,
    /// Closed by the current press; keeps the same click from opening it again.
    menu_before: Menu,
    search: Entity<input::TextInput>,
    finder: finder::Finder,
    /// Where the search box was drawn.
    search_at: Rc<Cell<Bounds<Pixels>>>,
    tabs: work::Tabs,
    tab_scroll: ScrollHandle,
    /// The dragged tab changed places and has not been drawn there yet.
    slides: slides::Slides,
    grab: Option<slides::Grab>,
    tab_moved: bool,
    /// The tab that is pressed or dragged.
    tab_held: Option<tabs::Held>,
    /// Where the panes of the current tab are, all together.
    panes_at: Rc<Cell<Bounds<Pixels>>>,
    marks: Marks,
    /// What the ends of the names of textures mean in this project.
    ends: clio_catalog::Ends,
    /// The set in the details panel, and which of its pictures is shown there.
    looked_at: Option<(String, String)>,
    shelves: Store<Shelves>,
    colls: Store<Collections>,
    folders: Store<Folders>,
    external: Store<External>,
    spaces: Store<clio_catalog::Spaces>,
    opened: Store<clio_catalog::Opened>,
    /// What was opened since that was written.
    visits: Vec<(String, i64)>,
    /// The tabs before a workspace took their place, and the one in front.
    tabs_before: Option<(Vec<clio_catalog::TabPref>, usize)>,
    /// The tab that was closed a moment ago.
    tab_gone: Option<tabs::Gone>,
    /// Own filters, for all projects.
    mine: Store<MyFilters>,
    shelf: shelf::Shelf,
    outside: Outside,
    /// Folders outside of the project that will be read again in a moment.
    outside_changed: HashSet<String>,
    /// Files in each collection, and how many of its files are gone.
    counts: HashMap<String, (usize, usize)>,
    counting: bool,
    /// The own filter being made or changed.
    form: Option<custom::Form>,
    tag_input: Entity<input::TextInput>,
    name_input: Entity<input::TextInput>,
    /// What is getting a new name.
    naming: Option<sidebar::SideRow>,
    /// What is selected in the side bar, which has the keyboard while `side_focus` is focused.
    side_at: Option<sidebar::SideRow>,
    side_focus: FocusHandle,
    /// Where the mouse went down on a favourite or a heading, and the place it is being dragged to.
    side_press: Option<Point<Pixels>>,
    /// A folder in the tree or in a path, which can be dragged onto the shelf.
    link_press: Option<(Point<Pixels>, String)>,
    side_to: Option<usize>,
    side_room: Option<(usize, f32)>,
    /// A folder, or a tab, that the middle button was pressed on.
    middle: Option<(Point<Pixels>, tabs::Middle)>,
    /// Files got new properties since the last listing.
    meta_changed: bool,
    relisting: bool,
    /// When the search text last changed, until the result is on screen.
    typed: Option<std::time::Instant>,
    error: Option<String>,
    /// What went wrong at the start, to be said again once the project is open.
    boot: Option<String>,
    note: Option<String>,
    loaded: bool,
    opening: u32,
    entries: Entries,
    prefs: Prefs,
    saved: Prefs,
    expanded: HashSet<String>,
    tree: Vec<TreeRow>,
    /// Place of each folder in `tree`.
    tree_at: HashMap<String, usize>,
    side: Vec<sidebar::SideRow>,
    side_list: ListState,
    /// Number of files in the project.
    assets: usize,
    /// The catalog has been compared with the disk.
    indexed: bool,
    layout: Layout,
    saved_layout: Layout,
    press: Option<(Point<Pixels>, String, bool)>,
    images: Images,
    shell: Icons,
    /// Programs for the file that the menu is about; nothing while Windows is asked.
    apps: Option<Vec<crate::launch::App>>,
    #[cfg(test)]
    launched: Vec<(PathBuf, crate::launch::How)>,
    /// Rows on screen in each pane and the size of their pictures, gathered while drawing.
    asks: [Option<(Range<usize>, f32)>; 2],
    drag: Option<Drag>,
    sent_visible: (Vec<String>, Vec<(String, u64)>),
    pending: usize,
    quick: quick::QuickLook,
    /// Windows of models, the newest last.
    models: Vec<WindowHandle<model::ModelWindow>>,
    /// The window in which channels are packed, whether it is on its way, and whether it is making something.
    pack: Option<WindowHandle<pack::PackWindow>>,
    pack_coming: bool,
    packing: Rc<Cell<bool>>,
    /// What the window that is being opened is to show, and the list around it.
    coming: Option<(model::Item, Vec<String>)>,
    /// This window itself.
    home: AnyWindowHandle,
    files: files::Files,
    rename_input: Entity<input::TextInput>,
    /// The first one is on screen.
    dialogs: VecDeque<dialog::Dialog>,
    menu_set: crate::menu::Menu,
    set: Settings,
    /// The tab with the settings, once it was opened.
    setup: Option<setup::Setup>,
    /// The light in there, once it was looked at.
    set_light: std::cell::OnceCell<Entity<light::LightPanel>>,
    ue: materials::Materials,
    /// The tools of the panes are being put in order; the dragged one, and the one it just changed places with.
    arranging: bool,
    part: Option<(String, Option<String>)>,
    /// Why the user's own data cannot be used. Nothing is written meanwhile.
    homeless: Option<String>,
    /// The data is being copied elsewhere.
    moving: bool,
    context: Option<context::ContextMenu>,
    picker: Option<picker::Picker>,
    /// Pixels of the screen for each of ours, as of the last drawing.
    dots: f32,
    /// Height of the window then.
    tall: Pixels,
    carry: Option<drop::Carry>,
    /// Places to drop files on, gathered while drawing.
    zones: Vec<(Bounds<Pixels>, String)>,
    /// Where the last clicked item and the panes were drawn.
    anchor_at: Rc<Cell<Bounds<Pixels>>>,
    pane_at: [Rc<Cell<Bounds<Pixels>>>; 2],
    help: help::Help,
    /// The heads of the lists as drawn, and the pressed one.
    head_at: [Rc<RefCell<Vec<(&'static str, Bounds<Pixels>)>>>; 2],
    head: Option<pane::HeadDrag>,
    edge: Option<widths::Edge>,
    /// How far each list is scrolled to the side.
    sideways: [ScrollHandle; 2],
    /// For measurements: logged once everything on screen has its picture.
    ready_logged: bool,
}

impl Main {
    pub fn new(arg: Option<PathBuf>, layout: Layout, (set, set_error): (Settings, Option<String>), window: &mut Window, cx: &mut Context<Self>) -> Self {
        let hwnd = match HasWindowHandle::window_handle(window).map(|h| h.as_raw()) {
            Ok(RawWindowHandle::Win32(h)) => h.hwnd.get(),
            _ => 0,
        };
        let (tx, mut rx) = unbounded::<Loaded>();
        cx.spawn(async move |this, cx| {
            while let Some(first) = rx.next().await {
                let mut batch = vec![first];
                while let Ok(l) = rx.try_recv() {
                    batch.push(l);
                }
                let r = this.update(cx, |m, cx| {
                    for l in batch {
                        m.images.insert(&l);
                        if l.image.is_none() {
                            // Cached file missing or damaged: have it made again.
                            if let (true, Some(o), Some(e)) = (outside(&l.rel), &m.open, m.outside.get(&l.rel).cloned()) {
                                if e.key == l.id.0 {
                                    m.outside.update(Entry { thumb: ThumbState::Pending, ..e });
                                    o.engine.thumb_lost(l.rel, l.id.0);
                                }
                            } else if let (Some(o), Some(e)) = (&m.open, m.entries.get_mut(&l.rel)) {
                                if e.key == l.id.0 {
                                    e.thumb = ThumbState::Pending;
                                    o.engine.thumb_lost(l.rel, l.id.0);
                                }
                            }
                        }
                    }
                    cx.notify();
                });
                if r.is_err() {
                    break;
                }
            }
        })
        .detach();
        let (made, mut ready) = unbounded();
        cx.spawn(async move |this, cx| {
            while let Some(first) = ready.next().await {
                let r = this.update(cx, |m, cx| {
                    m.shell.insert(first);
                    while let Ok(i) = ready.try_recv() {
                        m.shell.insert(i);
                    }
                    cx.notify();
                });
                if r.is_err() {
                    break;
                }
            }
        })
        .detach();
        // View state is written a moment after it changes, and on close.
        cx.spawn(async move |this, cx| {
            loop {
                cx.background_executor().timer(Duration::from_secs(2)).await;
                let r = this.update(cx, |m, cx| {
                    m.save_prefs();
                    if m.keep_opened() && m.colls.list.iter().any(|c| c.rule.as_ref().is_some_and(|r| r.from.is_some())) {
                        m.colls_changed(cx);
                    }
                });
                if r.is_err() {
                    break;
                }
            }
        })
        .detach();
        // They belong to this one.
        cx.on_release(|m, cx| {
            m.close_models(cx);
            m.close_pack(cx);
        }).detach();
        let me = cx.entity().downgrade();
        window.on_window_should_close(cx, move |w, cx| {
            me.update(cx, |m, cx| {
                m.save_prefs();
                m.keep_opened();
                m.may_close(w, cx)
            })
            .unwrap_or(true)
        });
        cx.observe_window_bounds(window, |m, w, _| {
            m.layout.window = match w.window_bounds() {
                WindowBounds::Windowed(b) => Some(saved_bounds(b, false)),
                WindowBounds::Maximized(b) | WindowBounds::Fullscreen(b) => Some(saved_bounds(b, true)),
            };
        })
        .detach();
        let focus = cx.focus_handle();
        window.focus(&focus, cx);
        // What had the keyboard is not drawn any more.
        cx.on_focus_lost(window, |m, w, cx| w.focus(&m.focus, cx)).detach();
        let recent = Recent::load();
        let search = cx.new(input::TextInput::new);
        cx.subscribe(&search, |m, s, _: &input::Changed, cx| {
            let text = s.read(cx).text().to_string();
            if m.tabs.cur().query.text != text {
                m.typed = Some(std::time::Instant::now());
                m.tabs.cur_mut().query.text = text;
                m.refilter(cx);
            }
        })
        .detach();
        let finder = finder::Finder::new(cx);
        let search_focus = search.read(cx).focus.clone();
        cx.on_focus(&search_focus, window, |m, _, cx| m.show_finder(cx)).detach();
        cx.on_blur(&search_focus, window, |m, w, cx| m.finder_left(w, cx)).detach();
        cx.on_blur(&finder.focus, window, |m, w, cx| m.finder_left(w, cx)).detach();
        let tag_input = cx.new(input::TextInput::new);
        tag_input.update(cx, |i, _| i.placeholder = "タグを追加（T）".into());
        cx.subscribe(&tag_input, |_, _, _: &input::Changed, cx| cx.notify()).detach();
        let name_input = cx.new(input::TextInput::new);
        let naming_focus = name_input.read(cx).focus.clone();
        cx.on_blur(&naming_focus, window, |m, w, cx| m.finish_naming(w, cx)).detach();
        let rename_input = cx.new(input::TextInput::new);
        let rename_focus = rename_input.read(cx).focus.clone();
        cx.on_blur(&rename_focus, window, |m, _, cx| {
            m.finish_rename(false, cx);
        }).detach();
        let homeless = clio_catalog::data_roots().err().map(|e| format!("{e:#}"));
        let (menu_set, menu_error) = crate::menu::Menu::load();
        let (mine, mine_error) = clio_catalog::config_dir().map_or_else(|e| (Store::default(), Some(format!("{e:#}"))), |d| Store::load(&d));
        let (outside_tx, outside_rx) = unbounded();
        let shelf = shelf::Shelf::new(cx);
        let start = arg.or_else(|| recent.roots.first().cloned());
        let ue = materials::Materials::new(cx);
        let boot = set_error.or(menu_error).or(mine_error).filter(|_| homeless.is_none());
        let mut m = Self {
            focus, hwnd, open: None, recent, projects: Default::default(), menu: Menu::None, menu_before: Menu::None, search, finder, search_at: Rc::default(), tabs: work::Tabs::load(&Prefs::default()), tab_scroll: ScrollHandle::new(), slides: Default::default(), grab: None, tab_moved: false, tab_held: None, panes_at: Rc::default(), marks: Marks::default(), ends: Default::default(), looked_at: None, shelves: Store::default(), colls: Store::default(), folders: Store::default(), external: Store::default(), spaces: Store::default(), opened: Store::default(), visits: vec![], tabs_before: None, tab_gone: None, mine, shelf, outside: Outside::new(outside_tx), outside_changed: HashSet::new(), counts: HashMap::new(), counting: false, form: None, tag_input, name_input, naming: None, side_at: None, side_focus: cx.focus_handle(), side_press: None, link_press: None, side_to: None, side_room: None, middle: None, meta_changed: false, relisting: false, typed: None, error: boot.clone(), boot, note: None, loaded: false, opening: 0,
            entries: Entries::new(), prefs: Prefs::default(), saved: Prefs::default(), expanded: HashSet::new(),
            tree: vec![], tree_at: HashMap::new(), side: vec![], side_list: ListState::new(0, ListAlignment::Top, px(200.0)), assets: 0, indexed: false, saved_layout: layout.clone(), layout, press: None,
            images: Images::new(move |l| drop(tx.unbounded_send(l))),
            shell: Icons::new(move |i| drop(made.unbounded_send(i))),
            apps: None,
            #[cfg(test)]
            launched: vec![],
            asks: [None, None], drag: None, sent_visible: Default::default(),
            pending: 0, quick: Default::default(), models: vec![], pack: None, pack_coming: false, packing: Rc::default(), coming: None, home: Window::window_handle(window), ready_logged: false,
            files: Default::default(), rename_input, dialogs: VecDeque::new(), menu_set, set, setup: None, ue, set_light: Default::default(), arranging: false, part: None, homeless, moving: false, context: None, picker: None, dots: 1.0, tall: px(480.0), carry: None, zones: vec![], anchor_at: Rc::default(), pane_at: Default::default(), head_at: Default::default(), head: None, edge: None, sideways: Default::default(), help: Default::default(),
        };
        filter::use_exts(&m.set.kinds);
        m.listen_to_jobs(window, cx);
        Self::listen_outside(outside_rx, window, cx);
        m.name_keys(cx);
        match start.filter(|_| m.homeless.is_none()) {
            Some(p) => m.open_project(p, window, cx),
            None => m.look_for_projects(cx),
        }
        m
    }

    fn save_prefs(&mut self) {
        if self.homeless.is_some() || self.moving {
            return;
        }
        // Not while a border is being dragged.
        if self.layout != self.saved_layout && self.drag.is_none() {
            match self.layout.save() {
                Ok(()) => self.saved_layout = self.layout.clone(),
                Err(e) => self.error = Some(format!("画面の配置を保存できません: {e:#}")),
            }
        }
        let Some(o) = &self.open else { return };
        let mut e: Vec<_> = self.expanded.iter().filter(|r| !outside(r)).cloned().collect();
        e.sort();
        self.prefs.expanded = e;
        if self.drag.is_none() {
            (self.prefs.tabs, self.prefs.tab) = (self.tabs.save(), self.tabs.at);
        }
        if self.prefs != self.saved {
            match o.project.save_prefs(&self.prefs) {
                Ok(()) => self.saved = self.prefs.clone(),
                Err(e) => self.error = Some(format!("設定を保存できません: {e:#}")),
            }
        }
    }

    // ---- projects ----

    fn open_project(&mut self, root: PathBuf, window: &mut Window, cx: &mut Context<Self>) {
        self.menu = Menu::None;
        if self.busy() {
            self.note = Some("ファイルの処理が終わってから切り替えてください".into());
            return cx.notify();
        }
        if self.ue.taking() {
            self.note = Some("UE マテリアルの取得が終わるか、中止してから切り替えてください".into());
            return cx.notify();
        }
        if self.packing.get() {
            self.note = Some(words::PACK_FIRST_SWITCH.into());
            return cx.notify();
        }
        self.opening += 1;
        let ticket = self.opening;
        self.projects.opens = Some(root.clone());
        // Off the UI thread: a sleeping disk or dead network path can take seconds.
        let job = cx.background_executor().spawn(async move { Project::open(&root) });
        cx.spawn_in(window, async move |this, cx| {
            let r = job.await;
            let _ = this.update_in(cx, |m, window, cx| {
                if m.opening == ticket {
                    m.projects.opens = None;
                    match r {
                        Ok(p) => m.switch_to(p, window, cx),
                        Err(e) => {
                            m.error = Some(format!("{e:#}"));
                            m.look_for_projects(cx);
                        }
                    }
                    cx.notify();
                }
            });
        })
        .detach();
    }

    /// Keeps what is to be kept of the open project, and ends everything about it.
    fn leave_project(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.save_prefs();
        self.keep_opened();
        self.close_quick(cx);
        self.close_models(cx);
        self.close_pack(cx);
        self.set_light = Default::default();
        self.forget_materials();
        self.forget_undo();
        self.open = None; // stops the old engine and its worker
        self.images.clear(window);
        self.entries.clear();
        self.sent_visible = Default::default();
        self.form = None;
        (self.error, self.note, self.loaded, self.pending, self.ready_logged) = (self.boot.take(), None, false, 0, false);
        (self.indexed, self.assets) = (false, 0);
    }

    fn switch_to(&mut self, mut project: Project, window: &mut Window, cx: &mut Context<Self>) {
        self.leave_project(window, cx);
        (project.hidden, self.outside.hidden) = (self.set.hidden, self.set.hidden);
        self.prefs = project.load_prefs();
        self.tabs = work::Tabs::load(&self.prefs);
        self.sync_search(cx);
        self.load_marks(&project);
        self.load_places(&project);
        self.load_splits();
        self.adopt_views();
        self.saved = self.prefs.clone();
        self.expanded = self.prefs.expanded.iter().cloned().collect();
        if let Err(e) = self.recent.push(&project.root) {
            self.error = Some(format!("履歴を保存できません: {e:#}"));
        }
        window.set_window_title(&format!("{} - Loom", project.name));
        let (tx, mut rx) = unbounded();
        let engine = Engine::start(project.clone(), !self.set.gray_models, tx);
        let events = cx.spawn_in(window, async move |this, cx| {
            while let Some(e) = rx.next().await {
                let mut batch = vec![e];
                while let Ok(e) = rx.try_recv() {
                    batch.push(e);
                }
                let r = this.update_in(cx, |m, window, cx| {
                    let found = batch.iter().any(|e| matches!(e, Event::Loaded(_) | Event::Changed(_))) || m.colls.list.iter().any(|c| c.rule.is_some()) && batch.iter().any(|e| matches!(e, Event::Thumb(_)));
                    m.engine_events(batch, window);
                    if found {
                        m.count_soon(cx);
                        if m.ue.uproject.is_none() {
                            m.look_for_materials(cx);
                        }
                    }
                    m.settle(window, cx);
                    m.relist_soon(cx);
                    m.sync_quick(cx);
                    m.sync_models(cx);
                    cx.notify();
                });
                if r.is_err() {
                    break;
                }
            }
        });
        self.open = Some(Open { project, engine, _events: events });
        self.take_ends();
        // The settings are of this project from now on, never what was typed for another one.
        self.fill_setup(cx);
        self.fill_ends(cx);
        self.relist();
    }

    fn engine_events(&mut self, batch: Vec<Event>, window: &mut Window) {
        let mut relist = false;
        for e in batch {
            match e {
                Event::Loaded(v) => {
                    log(|| format!("loaded {} entries", v.len()));
                    self.loaded = true;
                    self.entries = v.into_iter().map(|e| (e.rel.clone(), e)).collect();
                    relist = true;
                }
                Event::Changed(d) => {
                    let what = d.upserted.iter().map(|e| format!("+{}", e.rel)).chain(d.removed.iter().map(|r| format!("-{r}")));
                    let what: Vec<_> = what.take(20).collect();
                    // Logged after the frame that shows the change.
                    window.on_next_frame(move |w, _| w.on_next_frame(move |_, _| log(|| format!("shown {}", what.join(" ")))));
                    for r in &d.removed {
                        self.entries.remove(r);
                    }
                    for e in &d.upserted {
                        self.entries.insert(e.rel.clone(), e.clone());
                    }
                    // Before the guesses of the catalog.
                    self.take_notes();
                    self.follow(&d.moved, &d.upserted);
                    relist = true;
                }
                Event::Thumb(e) if outside(&e.rel) => {
                    self.meta_changed = true;
                    self.images.outdate(e.key);
                    self.outside.update(e);
                }
                Event::Thumb(e) => {
                    self.meta_changed = true;
                    self.images.outdate(e.key);
                    self.entries.insert(e.rel.clone(), e);
                }
                Event::Indexed(on) => {
                    if on && !self.indexed {
                        log(|| "indexed".into());
                    }
                    self.indexed = on;
                    if on && self.note.as_deref() == Some(stores::READING) {
                        self.note = Some("再読み込みが終わりました".into());
                    }
                }
                Event::Pending(n) => {
                    if n == 0 {
                        log(|| "thumbnails done".into());
                        if self.note.as_deref() == Some(stores::MAKING) {
                            self.note = Some("サムネイルの再生成が終わりました".into());
                        }
                    }
                    self.pending = n;
                }
                Event::Error(e) => {
                    log(|| format!("error {e:?}"));
                    self.error = e;
                }
            }
        }
        if relist {
            self.assets = self.entries.values().filter(|e| e.kind != Kind::Dir).count();
            self.relist();
        }
    }

    fn pick_folder(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.menu = Menu::None;
        let rx = cx.prompt_for_paths(PathPromptOptions {
            files: false,
            directories: true,
            multiple: false,
            prompt: Some("プロジェクトのフォルダを開く".into()),
        });
        cx.spawn_in(window, async move |this, cx| {
            if let Ok(Ok(Some(p))) = rx.await {
                if let Some(p) = p.into_iter().next() {
                    let _ = this.update_in(cx, |m, w, cx| m.open_project(p, w, cx));
                }
            }
        })
        .detach();
    }

    // ---- navigation and selection ----

    fn relist(&mut self) {
        // Before the first load the catalog is empty: keep the remembered folders.
        if self.loaded {
            let (all, colls, ext) = (&self.entries, &self.colls, &self.external);
            self.tabs.climb(|r| places::there(r, all, colls, ext));
        }
        self.tabs.views().for_each(|v| v.uncount());
        for i in 0..self.tabs.tab().panes.len() {
            self.list_pane(i);
        }
        self.build_tree();
    }

    fn list_pane(&mut self, i: usize) {
        let t = std::time::Instant::now();
        self.tend_outside();
        let v = self.tabs.pane(i);
        let (f, scope) = v.asks();
        let (mut seen, skip) = self.seen_by(&v.p.folder, if f.active() { scope } else { Scope::Folder });
        let sets = v.p.sets;
        let whole = (sets && f.active()).then(|| seen.clone());
        filter::narrow(&mut seen, &self.marks, f, skip);
        let own = self.by_opening(&v.p.folder) && v.p.sort == clio_catalog::SortKey::Name && !v.p.descending;
        let (items, all) = if sets {
            self.gather(seen, whole, (!own).then_some((v.p.sort, v.p.descending)))
        } else {
            (if own { seen.into_iter().map(|e| e.rel.clone()).collect() } else { filter::order(seen, v.p.sort, v.p.descending) }, HashMap::new())
        };
        let gone = v.anchor.as_ref().is_some_and(|a| if sets::is_set(a) { !all.contains_key(a) } else { self.entry(a).is_none() });
        let v = &mut self.tabs.tab_mut().panes[i];
        v.sets.all = all;
        v.items = Self::unfold(items, &mut v.sets);
        log(|| format!("listed {} of {} in {:.1} ms", v.items.len(), self.entries.len(), t.elapsed().as_secs_f64() * 1e3));
        if self.loaded && !v.selected.is_empty() {
            // What is not listed must not be copied or dragged along unseen.
            let listed: HashSet<&String> = v.items.iter().collect();
            v.selected.retain(|r| listed.contains(r));
            if v.selected.is_empty() {
                v.anchor = None;
            }
        }
        if gone {
            v.anchor = None;
        }
        self.count_kinds(i);
    }

    fn build_tree(&mut self) {
        self.tend_outside();
        let order: HashMap<&str, usize> = if self.set.tree_order { self.folders.order.iter().enumerate().map(|(i, p)| (p.path.as_str(), i)).collect() } else { HashMap::new() };
        self.tree = listing::tree(&self.entries, &self.expanded, &order);
        for d in &self.external.dirs {
            self.tree.extend(listing::branch(self.outside.entries(), d, &self.expanded, &|r| self.outside.is_read(r)));
        }
        self.build_side();
    }

    fn go(&mut self, rel: String, cx: &mut Context<Self>) {
        self.tabs.cur_mut().go(rel);
        self.arrived(cx);
    }

    fn up(&mut self, cx: &mut Context<Self>) {
        if self.can_go_up(&self.tabs.cur().p.folder) {
            let d = self.tabs.cur().p.folder.rsplit_once('/').map_or("", |(d, _)| d).to_string();
            self.go(d, cx);
        }
    }

    /// Not out of a folder outside of the project that the user has registered.
    fn can_go_up(&self, folder: &str) -> bool {
        !folder.is_empty() && places::coll_of(folder).is_none() && !self.external.dirs.iter().any(|d| d == folder)
    }

    fn press_item(&mut self, rel: &str, e: &MouseDownEvent, window: &mut Window, cx: &mut Context<Self>) {
        self.menu = Menu::None;
        self.note = None;
        let is_dir = self.entry(rel).is_some_and(|e| e.kind == Kind::Dir);
        if e.click_count == 2 && is_dir {
            self.clear_filter(cx);
            return self.go(rel.to_string(), cx);
        }
        if e.click_count == 2 && !e.modifiers.modified() {
            // Not the start of dragging it.
            self.press = None;
            let v = self.tabs.cur_mut();
            (v.selected, v.anchor) = ([rel.to_string()].into(), Some(rel.to_string()));
            return self.open_files(&self.selection(), false, window, cx);
        }
        let mut narrow = false;
        if e.modifiers.control {
            if !self.tabs.cur_mut().selected.remove(rel) {
                self.tabs.cur_mut().selected.insert(rel.to_string());
            }
        } else if e.modifiers.shift {
            let at = |r: &str| self.tabs.cur().items.iter().position(|i| i == r);
            if let (Some(a), Some(b)) = (self.tabs.cur().anchor.as_deref().and_then(at), at(rel)) {
                self.tabs.cur_mut().selected = self.tabs.cur().items[a.min(b)..=a.max(b)].iter().cloned().collect();
            } else {
                self.tabs.cur_mut().selected = [rel.to_string()].into();
            }
        } else if self.tabs.cur().selected.contains(rel) {
            // Might be the start of dragging the whole selection: decide on release.
            narrow = true;
        } else {
            self.tabs.cur_mut().selected = [rel.to_string()].into();
        }
        if !e.modifiers.shift || self.tabs.cur().anchor.is_none() {
            self.tabs.cur_mut().anchor = Some(rel.to_string());
        }
        self.press = Some((e.position, rel.to_string(), narrow));
        cx.notify();
    }

    fn mouse_move(&mut self, e: &MouseMoveEvent, window: &Window, cx: &mut Context<Self>) {
        if e.pressed_button != Some(MouseButton::Left) {
            (self.press, self.side_press, self.shelf.press, self.link_press) = (None, None, None, None);
            // Let go outside of the window.
            self.end_drag(cx);
            if self.head.take().is_some() | self.free_row(true) {
                cx.notify();
            }
            if self.side_to.take().is_some() {
                cx.notify();
            }
            if self.carry.take_if(|c| !c.outside).is_some() {
                cx.notify();
            }
            return;
        }
        if self.carry.is_some() {
            return self.carry_on(e, window, cx);
        }
        if self.move_head(e.position, cx) || self.move_row(e.position, cx) {
            return;
        }
        if self.drag.is_some() {
            return self.mouse_drag(e, window, cx);
        }
        if let Some(from) = self.side_press {
            if (e.position.y - from.y).abs() > px(5.0) {
                (self.side_press, self.drag) = (None, Some(Drag::SideRow));
                self.grab_side(from, e.position);
            }
            return;
        }
        let far = |from: Point<Pixels>| f32::from(e.position.x - from.x).abs().max(f32::from(e.position.y - from.y).abs()) >= 5.0;
        if let Some((_, tab, path)) = self.shelf.press.take_if(|p| far(p.0)) {
            return self.pick_up_shelved(tab, path, e, cx);
        }
        if let Some((_, rel)) = self.link_press.take_if(|p| far(p.0)) {
            return self.pick_up_link(&rel, e, cx);
        }
        let Some((from, rel, _)) = &self.press else { return };
        if !far(*from) {
            return;
        }
        let rel = rel.clone();
        self.press = None;
        self.pick_up(&rel, e, cx);
    }

    fn end_drag(&mut self, cx: &mut Context<Self>) {
        let d = self.drag.take();
        match d {
            Some(Drag::Slider) if self.ue_front() => {}
            Some(Drag::Slider) => self.keep_size(cx),
            Some(Drag::Width) => self.drop_edge(cx),
            Some(Drag::Shelf) => self.drop_shelf_tab(cx),
            // Let go outside of the window.
            Some(Drag::Tab) => {
                self.tab_held = None;
                cx.notify();
            }
            Some(Drag::Part) => {
                self.part = None;
                self.save_set(cx);
            }
            _ => {}
        }
        self.release();
    }

    fn mouse_up(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        match self.drag.take() {
            Some(Drag::SideRow) => self.drop_side(cx),
            Some(Drag::Tab) => self.drop_tab(cx),
            Some(Drag::Column) => self.drop_head(cx),
            Some(Drag::SetRow) => self.drop_row(cx),
            d => {
                self.drag = d;
                self.end_drag(cx);
            }
        }
        self.release();
        (self.side_press, self.shelf.press, self.link_press) = (None, None, None);
        self.menu_before = Menu::None;
        // GPUI tells nobody of files that are dropped from outside when the last thing it got was a key.
        if self.carry.as_ref().is_some_and(|c| c.outside) {
            cx.stop_active_drag(window);
        }
        if self.carry.is_some() {
            return self.let_go(window, cx);
        }
        if let Some((_, rel, true)) = self.press.take() {
            self.tabs.cur_mut().selected = [rel].into();
            cx.notify();
        }
    }

    fn slide(&mut self, x: Pixels, cx: &mut Context<Self>) {
        let b = if self.ue_front() { self.ue.slider.get() } else { self.tabs.cur().slider.get() };
        let t = ((x - b.left() - s(5.0)) / (b.size.width - s(10.0)).max(px(1.0))).clamp(0.0, 1.0);
        if self.ue_front() {
            return self.size_materials(MIN_TILE + t * (MAX_TILE - MIN_TILE), cx);
        }
        self.tabs.cur_mut().p.tile_size = (MIN_TILE + t * (MAX_TILE - MIN_TILE)).round();
        cx.notify();
    }

    fn select_all(&mut self, cx: &mut Context<Self>) {
        self.tabs.cur_mut().selected = self.tabs.cur().items.iter().cloned().collect();
        cx.notify();
    }

    /// Of the open folder when there are none.
    fn copy_paths(&mut self, rels: &[String], cx: &mut Context<Self>) {
        let Some(o) = &self.open else { return };
        let full = self.prefs.full_paths;
        if rels.is_empty() && places::coll_of(&self.tabs.cur().p.folder).is_some() {
            self.note = Some("パスをコピーするファイルを選んでください".into());
            return cx.notify();
        }
        let v: Vec<_> = if rels.is_empty() {
            vec![o.project.display_path(&self.tabs.cur().p.folder, full)]
        } else {
            rels.iter().map(|r| o.project.display_path(r, full)).collect()
        };
        self.note = Some(if v.len() == 1 { format!("コピーしました: {}", v[0]) } else { format!("{} 件のパスをコピーしました", v.len()) });
        cx.write_to_clipboard(ClipboardItem::new_string(v.join("\n")));
        cx.notify();
    }

    /// Selects the item `by` places further on and scrolls to it.
    fn step(&mut self, by: isize, files_only: bool, window: &Window, cx: &mut Context<Self>) {
        let at = self.tabs.cur().anchor.as_ref().and_then(|a| self.tabs.cur().items.iter().position(|i| i == a));
        let is_file = |r: &String| self.entry(r).is_some_and(|e| e.kind != Kind::Dir);
        let last = self.tabs.cur().items.len() as isize - 1;
        let mut i = match at {
            Some(i) => i as isize + by,
            None => 0,
        };
        while files_only && self.tabs.cur().items.get(i as usize).is_some_and(|r| !is_file(r)) {
            i += by.signum();
        }
        if !(0..=last).contains(&i) {
            return;
        }
        let rel = self.tabs.cur().items[i as usize].clone();
        self.tabs.cur_mut().selected = [rel.clone()].into();
        self.tabs.cur_mut().anchor = Some(rel);
        let row = if self.tabs.cur().p.view == ViewMode::Tile { i as usize / self.columns(window) } else { i as usize };
        self.tabs.cur().scroll.scroll_to_item(row, ScrollStrategy::Nearest);
        cx.notify();
    }

    /// Text that is being put together by an input method: its keys are nobody else's.
    fn composing(&self, cx: &App) -> bool {
        [&self.search, &self.tag_input, &self.name_input, &self.rename_input, &self.ue.search].into_iter().chain(self.setup.iter().flat_map(|x| x.inputs())).any(|i| i.read(cx).composing())
    }

    /// The command that a key stands for here.
    fn command_of(&self, e: &KeyDownEvent, window: &Window, cx: &App) -> Option<&'static crate::keys::Command> {
        let c = self.set.keys.find(&e.keystroke)?;
        let m = &e.keystroke.modifiers;
        let typing = self.typing(window, cx) || self.form.as_ref().is_some_and(|f| f.has_focus(window, cx)) || self.setup.as_ref().is_some_and(|x| x.typing(window, cx));
        // A letter alone belongs to the text.
        let text = e.keystroke.key.chars().count() == 1 || e.keystroke.key == "space";
        (!self.composing(cx) && (!typing || c.anywhere && (m.control || m.alt || !text))).then_some(c)
    }

    fn key(&mut self, e: &KeyDownEvent, window: &mut Window, cx: &mut Context<Self>) {
        let k = &e.keystroke;
        if !self.setup.as_ref().is_some_and(|x| x.front && x.recording()) && self.help_key(e, window, cx) {
            return;
        }
        if !self.dialogs.is_empty() {
            return self.dialog_key(e, window, cx);
        }
        if self.picker.is_some() {
            return self.picker_key(e, window, cx);
        }
        if self.record_key(e, window, cx) {
            return;
        }
        let cmd = self.command_of(e, window, cx);
        let scope = match cmd.map(|c| c.id) {
            _ if self.carry.is_some() => None,
            Some("search-folder") => Some(Scope::Folder),
            Some("search-below") => Some(Scope::Below),
            Some("search-all") => Some(Scope::Project),
            _ => None,
        };
        if let Some(s) = scope {
            cx.stop_propagation();
            if self.ue_front() && s == Scope::Folder {
                return self.search_materials(window, cx);
            }
            return self.search_in(s, window, cx);
        }
        if self.context.is_some() {
            return self.context_key(e, window, cx);
        }
        if self.carry.is_some() {
            // Nothing may change under files that are being dragged.
            if k.key == "escape" {
                self.carry = None;
                cx.notify();
            }
            return;
        }
        if matches!(self.drag, Some(Drag::SideRow | Drag::Column | Drag::SetRow | Drag::Width | Drag::Shelf | Drag::Tab)) {
            if k.key == "escape" {
                self.shelf.tab_to = None;
                self.release();
                self.give_up_tab();
                if self.drag == Some(Drag::Width) {
                    self.give_up_edge();
                }
                (self.drag, self.side_to) = (None, None);
                self.free_row(false);
                if let Some(h) = &mut self.head {
                    h.to = None;
                }
                cx.notify();
            }
            return;
        }
        if self.form.as_ref().is_some_and(|f| f.has_focus(window, cx)) {
            return self.custom_key(e, window, cx);
        }
        if self.shelf.focus.is_focused(window) && self.shelf_key(e, cmd, window, cx) {
            return;
        }
        if self.side_focus.is_focused(window) && self.side_key(e, cmd, window, cx) {
            return;
        }
        if let Some(c) = cmd.filter(|c| c.anywhere && !self.quick.is_open()) {
            return self.run(c.id, window, cx);
        }
        if self.ue_front() {
            return self.materials_key(e, window, cx);
        }
        let elsewhere = self.typing(window, cx) || self.search.read(cx).focus.is_focused(window) || self.finder.focus.is_focused(window);
        if self.setup_front() || self.arranging && !elsewhere && (["tab", "escape"].contains(&k.key.as_str()) || !self.focus.is_focused(window)) {
            return self.setup_key(e, window, cx);
        }
        if self.search.read(cx).focus.is_focused(window) {
            return self.search_key(e, window, cx);
        }
        if self.finder.focus.is_focused(window) {
            return self.finder_key(e, window, cx);
        }
        if self.typing(window, cx) {
            return self.marks_key(e, window, cx);
        }
        if self.quick.is_open() {
            return self.quick_key(e, window, cx);
        }
        if self.edge_key(e, cx) {
            return cx.stop_propagation();
        }
        let m = &e.keystroke.modifiers;
        let row = if self.tabs.cur().p.view == ViewMode::Tile { self.columns(window) as isize } else { 1 };
        if k.key == "escape" && self.form.is_some() {
            return self.close_form(window, cx);
        }
        if let Some(c) = cmd {
            return self.run(c.id, window, cx);
        }
        // Keys that are always the same (`keys::FIXED`).
        match e.keystroke.key.as_str() {
            "c" | "x" if m.control && !m.shift => self.copy_files(&self.selection(), k.key == "x", cx),
            "v" if m.control && !m.shift && self.loaded => self.paste(&self.tabs.cur().p.folder.clone(), cx),
            "z" if m.control && m.shift => self.undo(true, cx),
            "z" if m.control => self.undo(false, cx),
            "y" if m.control => self.undo(true, cx),
            "delete" if !m.control && !m.shift && !m.alt => match (places::coll_of(&self.tabs.cur().p.folder), self.own_coll()) {
                (None, _) => self.ask_delete(&self.selection(), window, cx),
                (_, Some(id)) => self.uncollect(id, &self.selection(), cx),
                _ => {
                    self.note = Some("自動のコレクションからは外せません（ごみ箱へは右クリックから）".into());
                    cx.notify();
                }
            },
            "delete" if m.shift => {
                self.note = Some("完全な削除はできません（Delete でごみ箱に入れます）".into());
                cx.notify();
            }
            "menu" => self.context_by_key(window, cx),
            "f10" if m.shift => self.context_by_key(window, cx),
            "a" if m.control => self.select_all(cx),
            "backspace" => self.up(cx),
            "tab" if m.shift => self.enter_shelf(window, cx),
            "tab" => self.enter_side(window, cx),
            "left" => self.step(-1, false, window, cx),
            "right" => self.step(1, false, window, cx),
            "up" => self.step(-row, false, window, cx),
            "down" => self.step(row, false, window, cx),
            "enter" => {
                if let Some(a) = self.tabs.cur().anchor.clone().filter(|a| self.entry(a).is_some_and(|e| e.kind == Kind::Dir)) {
                    self.clear_filter(cx);
                    self.go(a, cx);
                } else if !e.is_held {
                    // Held down, it would start one program after another.
                    self.open_files(&self.selection(), false, window, cx);
                }
            }
            "escape" => {
                self.menu = Menu::None;
                self.tabs.cur_mut().selected.clear();
                cx.notify();
            }
            _ => {}
        }
    }

    /// Does what a command says (`keys::GROUPS`), whether or not it has a button.
    fn run(&mut self, id: &str, window: &mut Window, cx: &mut Context<Self>) {
        // Or a letter would be typed into the box that gets the keyboard now.
        cx.stop_propagation();
        match id {
            _ if self.homeless.is_some() => return,
            "settings" => return self.open_setup(None, window, cx),
            "close-tab" if self.files_hidden() || self.open.is_some() => return self.close_tab(cx),
            _ if self.open.is_none() => return,
            "new-tab" => return self.new_tab(cx),
            "back" => return self.travel(true, cx),
            "forward" => return self.travel(false, cx),
            "up" => return self.up(cx),
            // The rest is about files that cannot be seen now.
            "refresh" if self.ue_front() => return self.look_for_materials(cx),
            "larger" | "smaller" if self.ue_front() => return self.size_materials(self.prefs.ue.tile_size + if id == "larger" { 12.0 } else { -12.0 }, cx),
            _ if self.files_hidden() => return,
            _ => {}
        }
        let sel = self.selection();
        match id {
            "quick" => self.open_quick(false, cx),
            "rename" => self.rename_selected(window, cx),
            "pack" => self.pack_chosen(cx),
            "new-folder" if self.loaded => self.new_folder(&self.tabs.cur().p.folder.clone(), cx),
            "copy-path" => self.copy_paths(&sel, cx),
            "copy-var" => self.copy_var(&sel, window, cx),
            "favorite" => self.toggle_favorite(cx),
            "tag" => self.focus_tags(window, cx),
            "shelf" => self.add_to_shelf(&sel, None, usize::MAX, cx),
            "collect" if sel.is_empty() => {
                self.note = Some("コレクションに入れるファイルを選んでください".into());
                cx.notify();
            }
            "collect" => self.open_context(context::On::Collect, sel, self.anchor_at.get().center(), window, cx),
            "to-copy" | "to-move" => self.to_other(&sel, id == "to-copy", cx),
            "into-new" => self.into_new(&sel, cx),
            "properties" if !sel.is_empty() || places::coll_of(&self.tabs.cur().p.folder).is_none() => {
                let at = self.anchor_at.get().center();
                self.properties(&sel, &self.tabs.cur().p.folder.clone(), at, window, cx)
            }
            "terminal" => {
                let folder = &self.tabs.cur().p.folder;
                let dir = match &sel[..] {
                    [one] if self.entry(one).is_some_and(|e| e.kind == Kind::Dir) => one,
                    _ => folder,
                };
                if let Some(o) = self.open.as_ref().filter(|_| places::coll_of(dir).is_none()) {
                    if let Err(e) = crate::launch::terminal(&o.project.abs(dir)) {
                        self.error = Some(e);
                    }
                }
                cx.notify();
            }
            "refresh" => {
                if let Some(o) = &self.open {
                    o.engine.look_again();
                    self.outside.refresh(|r| o.project.abs(r));
                    self.note = Some("ディスクの内容を読み直しています".into());
                }
                cx.notify();
            }
            "reveal" if sel.len() > 1 => self.reveal_all(&sel, cx),
            "reveal" => {
                if let Some(o) = self.open.as_ref().filter(|_| sel.len() < 2 && places::coll_of(&self.tabs.cur().p.folder).is_none() || sel.len() == 1) {
                    cx.reveal_path(&o.project.abs(sel.first().unwrap_or(&self.tabs.cur().p.folder)));
                }
            }
            "tiles" => self.set_view(ViewMode::Tile, cx),
            "list" => self.set_view(ViewMode::List, cx),
            "larger" => self.resize_tiles(12.0, cx),
            "smaller" => self.resize_tiles(-12.0, cx),
            "sort" => self.open_context(context::On::Sort, vec![], self.pane_at[self.tabs.tab().at].get().origin + point(s(20.0), s(10.0)), window, cx),
            "filters" => self.toggle_filters(cx),
            "fold-set" => self.turn_sets_chosen(cx),
            "sets" => self.turn_sets(cx),
            "star" => self.toggle_folder_favorite(cx),
            "split-h" => self.split(false, cx),
            "split-v" => self.split(true, cx),
            "apart" => self.apart(self.tabs.tab().id, cx),
            "close-pane" if self.tabs.tab().panes.len() > 1 => self.close_pane(cx),
            "other-pane" if self.tabs.tab().panes.len() > 1 => self.activate(1 - self.tabs.tab().at, cx),
            _ => {}
        }
    }

    fn toggle_filters(&mut self, cx: &mut Context<Self>) {
        let v = self.tabs.cur_mut();
        v.filters_open = !v.filters_open;
        self.count_kinds(self.tabs.tab().at);
        cx.notify();
    }

}

fn saved_bounds(b: Bounds<Pixels>, maximized: bool) -> SavedWindow {
    let [x, y, width, height] = [b.origin.x, b.origin.y, b.size.width, b.size.height].map(f32::from);
    SavedWindow { x, y, width, height, maximized }
}

/// Clears GPUI's idea of a held button: the drag loop consumed the real release.
fn release_mouse(hwnd: isize) {
    use windows::Win32::Foundation::{HWND, LPARAM, WPARAM};
    use windows::Win32::UI::WindowsAndMessaging::{PostMessageW, WM_LBUTTONUP};
    let _ = unsafe { PostMessageW(Some(HWND(hwnd as *mut _)), WM_LBUTTONUP, WPARAM(0), LPARAM(-1)) };
}

fn local_time(unix_100ns: i64) -> String {
    use windows::Win32::Foundation::{FILETIME, SYSTEMTIME};
    use windows::Win32::System::Time::{FileTimeToSystemTime, SystemTimeToTzSpecificLocalTime};
    let t = (unix_100ns + 116_444_736_000_000_000) as u64;
    let ft = FILETIME { dwLowDateTime: t as u32, dwHighDateTime: (t >> 32) as u32 };
    let (mut utc, mut s) = (SYSTEMTIME::default(), SYSTEMTIME::default());
    let ok = unsafe { FileTimeToSystemTime(&ft, &mut utc).is_ok() && SystemTimeToTzSpecificLocalTime(None, &utc, &mut s).is_ok() };
    if !ok {
        return "-".into();
    }
    format!("{}/{:02}/{:02} {:02}:{:02}", s.wYear, s.wMonth, s.wDay, s.wHour, s.wMinute)
}

