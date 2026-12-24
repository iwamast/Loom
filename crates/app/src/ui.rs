//! Main window: folder tree, one file pane, details panel.
mod find;
mod input;
mod marks;
mod quick;

use crate::engine::{Engine, Event};
use crate::filter::{self, Filter};
use crate::images::{Images, Loaded, Want};
use crate::listing::{self, Entries, TreeRow};
use crate::{dragout, log};
use clio_catalog::{Entry, Kind, Marks, Prefs, Project, Recent, ThumbState, ViewMode};
use futures::StreamExt;
use futures::channel::mpsc::unbounded;
use gpui::prelude::FluentBuilder;
use gpui::*;
use raw_window_handle::{HasWindowHandle, RawWindowHandle};
use std::cell::Cell;
use std::collections::{BTreeSet, HashSet};
use std::ops::Range;
use std::path::PathBuf;
use std::rc::Rc;
use std::time::Duration;

const TREE_W: f32 = 250.0;
const DETAILS_W: f32 = 290.0;
const LABEL_H: f32 = 22.0;
const GAP: f32 = 8.0;
const ROW_H: f32 = 24.0;
const MIN_TILE: f32 = 64.0;
const MAX_TILE: f32 = 256.0;

// Neutral, low-saturation greys in the spirit of the Unreal editor.
const BG: u32 = 0x1a1a1a;
const PANEL: u32 = 0x242424;
const BAR: u32 = 0x2f2f2f;
const LINE: u32 = 0x111111;
const HOVER: u32 = 0x383838;
const SELECT: u32 = 0x3d5166;
const TEXT: u32 = 0xc8c8c8;
const DIM: u32 = 0x8a8a8a;
const WARN: u32 = 0xd0a060;

#[derive(Clone, Copy, PartialEq)]
enum Menu {
    None,
    Project,
    Res,
    Tris,
    Tags,
    Sort,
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
    menu: Menu,
    search: Entity<input::TextInput>,
    filter: Filter,
    marks: Marks,
    tag_input: Entity<input::TextInput>,
    name_input: Entity<input::TextInput>,
    /// Favourite whose name is being typed.
    naming: Option<String>,
    /// Favourite clicked last.
    favorite: Option<String>,
    /// Files got new properties since the last listing.
    meta_changed: bool,
    relisting: bool,
    /// When the search text last changed, until the result is on screen.
    typed: Option<std::time::Instant>,
    error: Option<String>,
    note: Option<String>,
    loaded: bool,
    opening: u32,
    entries: Entries,
    prefs: Prefs,
    saved: Prefs,
    expanded: HashSet<String>,
    items: Vec<String>,
    tree: Vec<TreeRow>,
    selected: BTreeSet<String>,
    /// Last clicked item: shift-range anchor and the one shown in the details panel.
    anchor: Option<String>,
    press: Option<(Point<Pixels>, String, bool)>,
    images: Images,
    scroll: UniformListScrollHandle,
    slider: Rc<Cell<Bounds<Pixels>>>,
    sliding: bool,
    sent_visible: Vec<String>,
    pending: usize,
    quick: quick::QuickLook,
    /// For measurements: logged once everything on screen has its picture.
    ready_logged: bool,
}

fn text(s: impl Into<SharedString>) -> Div {
    div().truncate().child(s.into())
}

fn button(id: impl Into<ElementId>, label: impl Into<SharedString>) -> Stateful<Div> {
    div()
        .id(id)
        .flex_none()
        .px(px(8.0))
        .py(px(2.0))
        .rounded(px(3.0))
        .bg(rgb(0x3a3a3a))
        .hover(|s| s.bg(rgb(0x4a4a4a)))
        .cursor_pointer()
        .child(label.into())
}

impl Main {
    pub fn new(arg: Option<PathBuf>, window: &mut Window, cx: &mut Context<Self>) -> Self {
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
                            if let (Some(o), Some(e)) = (&m.open, m.entries.get_mut(&l.rel)) {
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
        // View state is written a moment after it changes, and on close.
        cx.spawn(async move |this, cx| {
            loop {
                cx.background_executor().timer(Duration::from_secs(2)).await;
                if this.update(cx, |m, _| m.save_prefs()).is_err() {
                    break;
                }
            }
        })
        .detach();
        let me = cx.entity().downgrade();
        window.on_window_should_close(cx, move |_, cx| {
            let _ = me.update(cx, |m, _| m.save_prefs());
            true
        });
        let focus = cx.focus_handle();
        window.focus(&focus, cx);
        let recent = Recent::load();
        let search = cx.new(input::TextInput::new);
        cx.subscribe(&search, |m, s, _: &input::Changed, cx| {
            m.typed = Some(std::time::Instant::now());
            m.filter.text = s.read(cx).text().to_string();
            m.refilter(cx);
        })
        .detach();
        let tag_input = cx.new(input::TextInput::new);
        tag_input.update(cx, |i, _| i.placeholder = "タグを追加（T）".into());
        cx.subscribe(&tag_input, |_, _, _: &input::Changed, cx| cx.notify()).detach();
        let name_input = cx.new(input::TextInput::new);
        let naming_focus = name_input.read(cx).focus.clone();
        cx.on_blur(&naming_focus, window, |m, _, cx| m.finish_naming(cx)).detach();
        let start = arg.or_else(|| recent.roots.first().cloned());
        let mut m = Self {
            focus, hwnd, open: None, recent, menu: Menu::None, search, filter: Filter::default(), marks: Marks::default(), tag_input, name_input, naming: None, favorite: None, meta_changed: false, relisting: false, typed: None, error: None, note: None, loaded: false, opening: 0,
            entries: Entries::new(), prefs: Prefs::default(), saved: Prefs::default(), expanded: HashSet::new(),
            items: vec![], tree: vec![], selected: BTreeSet::new(), anchor: None, press: None,
            images: Images::new(move |l| drop(tx.unbounded_send(l))),
            scroll: UniformListScrollHandle::new(), slider: Rc::default(), sliding: false, sent_visible: vec![],
            pending: 0, quick: Default::default(), ready_logged: false,
        };
        if let Some(p) = start {
            m.open_project(p, window, cx);
        }
        m
    }

    fn save_prefs(&mut self) {
        let Some(o) = &self.open else { return };
        let mut e: Vec<_> = self.expanded.iter().cloned().collect();
        e.sort();
        self.prefs.expanded = e;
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
        self.opening += 1;
        let ticket = self.opening;
        // Off the UI thread: a sleeping disk or dead network path can take seconds.
        let job = cx.background_executor().spawn(async move { Project::open(&root) });
        cx.spawn_in(window, async move |this, cx| {
            let r = job.await;
            let _ = this.update_in(cx, |m, window, cx| {
                if m.opening == ticket {
                    match r {
                        Ok(p) => m.switch_to(p, window, cx),
                        Err(e) => m.error = Some(format!("{e:#}")),
                    }
                    cx.notify();
                }
            });
        })
        .detach();
    }

    fn switch_to(&mut self, project: Project, window: &mut Window, cx: &mut Context<Self>) {
        self.save_prefs();
        self.close_quick(cx);
        self.clear_filter(cx);
        self.open = None; // stops the old engine and its worker
        self.images.clear(window);
        self.entries.clear();
        self.selected.clear();
        self.anchor = None;
        self.sent_visible.clear();
        (self.error, self.note, self.loaded, self.pending, self.ready_logged) = (None, None, false, 0, false);
        self.prefs = project.load_prefs();
        self.load_marks(&project);
        self.saved = self.prefs.clone();
        self.expanded = self.prefs.expanded.iter().cloned().collect();
        if let Err(e) = self.recent.push(&project.root) {
            self.error = Some(format!("履歴を保存できません: {e:#}"));
        }
        window.set_window_title(&format!("{} - Cliotheca", project.name));
        let (tx, mut rx) = unbounded();
        let engine = Engine::start(project.clone(), tx);
        let events = cx.spawn_in(window, async move |this, cx| {
            while let Some(e) = rx.next().await {
                let mut batch = vec![e];
                while let Ok(e) = rx.try_recv() {
                    batch.push(e);
                }
                let r = this.update_in(cx, |m, window, cx| {
                    m.engine_events(batch, window);
                    m.relist_soon(cx);
                    m.sync_quick(cx);
                    cx.notify();
                });
                if r.is_err() {
                    break;
                }
            }
        });
        self.open = Some(Open { project, engine, _events: events });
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
                        self.selected.remove(r);
                    }
                    for e in &d.upserted {
                        self.entries.insert(e.rel.clone(), e.clone());
                    }
                    self.follow(&d.moved, &d.upserted);
                    relist = true;
                }
                Event::Thumb(e) => {
                    self.meta_changed = true;
                    self.entries.insert(e.rel.clone(), e);
                }
                Event::Pending(n) => {
                    if n == 0 {
                        log(|| "thumbnails done".into());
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
        // Before the first load the catalog is empty: keep the remembered folder.
        if self.loaded {
            while !self.prefs.folder.is_empty() && self.entries.get(&self.prefs.folder).is_none_or(|e| e.kind != Kind::Dir) {
                self.prefs.folder = self.prefs.folder.rsplit_once('/').map_or(String::new(), |(d, _)| d.to_string());
            }
        }
        let t = std::time::Instant::now();
        let p = &self.prefs;
        self.items = filter::list(&self.entries, &self.marks, &p.folder, &self.filter, p.deep, p.sort, p.descending);
        log(|| format!("listed {} of {} in {:.1} ms", self.items.len(), self.entries.len(), t.elapsed().as_secs_f64() * 1e3));
        if self.loaded && !self.selected.is_empty() {
            // What is not listed must not be copied or dragged along unseen.
            let listed: HashSet<&String> = self.items.iter().collect();
            self.selected.retain(|r| listed.contains(r));
            if self.selected.is_empty() {
                self.anchor = None;
            }
        }
        self.tree = listing::tree(&self.entries, &self.expanded);
        if self.anchor.as_ref().is_some_and(|a| !self.entries.contains_key(a)) {
            self.anchor = None;
        }
    }

    fn go(&mut self, rel: String, cx: &mut Context<Self>) {
        let mut up = rel.as_str();
        while let Some((d, _)) = up.rsplit_once('/') {
            self.expanded.insert(d.to_string());
            up = d;
        }
        self.prefs.folder = rel;
        self.selected.clear();
        self.anchor = None;
        self.scroll.0.borrow().base_handle.set_offset(point(px(0.0), px(0.0)));
        self.relist();
        cx.notify();
    }

    fn up(&mut self, cx: &mut Context<Self>) {
        if !self.prefs.folder.is_empty() {
            let d = self.prefs.folder.rsplit_once('/').map_or("", |(d, _)| d).to_string();
            self.go(d, cx);
        }
    }

    fn press_item(&mut self, rel: &str, e: &MouseDownEvent, cx: &mut Context<Self>) {
        self.menu = Menu::None;
        self.note = None;
        let is_dir = self.entries.get(rel).is_some_and(|e| e.kind == Kind::Dir);
        if e.click_count == 2 && is_dir {
            self.clear_filter(cx);
            return self.go(rel.to_string(), cx);
        }
        let mut narrow = false;
        if e.modifiers.control {
            if !self.selected.remove(rel) {
                self.selected.insert(rel.to_string());
            }
        } else if e.modifiers.shift {
            let at = |r: &str| self.items.iter().position(|i| i == r);
            if let (Some(a), Some(b)) = (self.anchor.as_deref().and_then(at), at(rel)) {
                self.selected = self.items[a.min(b)..=a.max(b)].iter().cloned().collect();
            } else {
                self.selected = [rel.to_string()].into();
            }
        } else if self.selected.contains(rel) {
            // Might be the start of dragging the whole selection: decide on release.
            narrow = true;
        } else {
            self.selected = [rel.to_string()].into();
        }
        if !e.modifiers.shift || self.anchor.is_none() {
            self.anchor = Some(rel.to_string());
        }
        self.press = Some((e.position, rel.to_string(), narrow));
        cx.notify();
    }

    fn mouse_move(&mut self, e: &MouseMoveEvent, cx: &mut Context<Self>) {
        if e.pressed_button != Some(MouseButton::Left) {
            self.press = None;
            self.sliding = false;
            return;
        }
        if self.sliding {
            return self.slide(e.position.x, cx);
        }
        let Some((from, rel, _)) = &self.press else { return };
        let d = e.position - *from;
        if f32::from(d.x).abs().max(f32::from(d.y).abs()) < 5.0 {
            return;
        }
        let Some(o) = &self.open else { return };
        let paths: Vec<PathBuf> = if self.selected.contains(rel) {
            self.selected.iter().map(|r| o.project.abs(r)).collect()
        } else {
            vec![o.project.abs(rel)]
        };
        self.press = None;
        let hwnd = self.hwnd;
        // The drag runs its own message loop, so it must not start while GPUI's state is borrowed.
        cx.spawn(async move |this, cx| {
            let r = dragout::drag_files(hwnd, &paths);
            release_mouse(hwnd);
            log(|| format!("drag finished: {r:?}"));
            if let Err(e) = r {
                let _ = this.update(cx, |m, cx| {
                    m.error = Some(format!("ドラッグできません: {e:#}"));
                    cx.notify();
                });
            }
        })
        .detach();
    }

    fn mouse_up(&mut self, cx: &mut Context<Self>) {
        self.sliding = false;
        if let Some((_, rel, true)) = self.press.take() {
            self.selected = [rel].into();
            cx.notify();
        }
    }

    fn slide(&mut self, x: Pixels, cx: &mut Context<Self>) {
        let b = self.slider.get();
        let t = ((x - b.left()) / b.size.width.max(px(1.0))).clamp(0.0, 1.0);
        self.prefs.tile_size = (MIN_TILE + t * (MAX_TILE - MIN_TILE)).round();
        cx.notify();
    }

    fn copy_paths(&mut self, cx: &mut Context<Self>) {
        let Some(o) = &self.open else { return };
        let full = self.prefs.full_paths;
        let v: Vec<_> = if self.selected.is_empty() {
            vec![o.project.display_path(&self.prefs.folder, full)]
        } else {
            self.selected.iter().map(|r| o.project.display_path(r, full)).collect()
        };
        self.note = Some(if v.len() == 1 { format!("コピーしました: {}", v[0]) } else { format!("{} 件のパスをコピーしました", v.len()) });
        cx.write_to_clipboard(ClipboardItem::new_string(v.join("\n")));
        cx.notify();
    }

    /// Selects the item `by` places further on and scrolls to it.
    fn step(&mut self, by: isize, files_only: bool, window: &Window, cx: &mut Context<Self>) {
        let at = self.anchor.as_ref().and_then(|a| self.items.iter().position(|i| i == a));
        let is_file = |r: &String| self.entries.get(r).is_some_and(|e| e.kind != Kind::Dir);
        let last = self.items.len() as isize - 1;
        let mut i = match at {
            Some(i) => i as isize + by,
            None => 0,
        };
        while files_only && self.items.get(i as usize).is_some_and(|r| !is_file(r)) {
            i += by.signum();
        }
        if !(0..=last).contains(&i) {
            return;
        }
        let rel = self.items[i as usize].clone();
        self.selected = [rel.clone()].into();
        self.anchor = Some(rel);
        let row = if self.prefs.view == ViewMode::Tile { i as usize / self.columns(window) } else { i as usize };
        self.scroll.scroll_to_item(row, ScrollStrategy::Nearest);
        cx.notify();
    }

    fn key(&mut self, e: &KeyDownEvent, window: &mut Window, cx: &mut Context<Self>) {
        if self.search.read(cx).focus.is_focused(window) {
            return self.search_key(e, window, cx);
        }
        if self.typing(window, cx) {
            return self.marks_key(e, window, cx);
        }
        if self.quick.is_open() {
            return self.quick_key(e, window, cx);
        }
        let m = &e.keystroke.modifiers;
        let row = if self.prefs.view == ViewMode::Tile { self.columns(window) as isize } else { 1 };
        match e.keystroke.key.as_str() {
            "c" if m.control => self.copy_paths(cx),
            "a" if m.control => {
                self.selected = self.items.iter().cloned().collect();
                cx.notify();
            }
            "f" if m.control => self.focus_search(window, cx),
            "d" if m.control => self.toggle_favorite(cx),
            "t" if !m.control && !m.alt => {
                self.focus_tags(window, cx);
                // Or the letter itself would be typed into the box.
                cx.stop_propagation();
            }
            "f2" => self.start_naming(window, cx),
            "backspace" => self.up(cx),
            "space" => self.open_quick(false, cx),
            "left" => self.step(-1, false, window, cx),
            "right" => self.step(1, false, window, cx),
            "up" => self.step(-row, false, window, cx),
            "down" => self.step(row, false, window, cx),
            "enter" => {
                if let Some(a) = self.anchor.clone().filter(|a| self.entries.get(a).is_some_and(|e| e.kind == Kind::Dir)) {
                    self.clear_filter(cx);
                    self.go(a, cx);
                }
            }
            "escape" => {
                self.menu = Menu::None;
                self.selected.clear();
                cx.notify();
            }
            _ => {}
        }
    }

    // ---- file pane ----

    fn columns(&self, window: &Window) -> usize {
        let details = if self.prefs.details_open { DETAILS_W } else { 0.0 };
        let w = f32::from(window.viewport_size().width) - TREE_W - details - GAP;
        ((w / (self.prefs.tile_size + GAP)) as usize).max(1)
    }

    /// Picture or icon for an entry, filling its parent.
    fn picture(&mut self, e: &Entry, px_size: f32, scale: f32) -> AnyElement {
        if e.thumb == ThumbState::Ready {
            if let Some(i) = self.images.get((e.key, px_size * scale > 128.0)) {
                return img(i).size_full().object_fit(ObjectFit::Contain).into_any_element();
            }
        }
        let small = px_size < 40.0;
        let center = div().size_full().flex().items_center().justify_center();
        if e.kind == Kind::Dir {
            let w = px_size * 0.6;
            return center
                .child(
                    div()
                        .w(px(w))
                        .child(div().w(px(w * 0.45)).h(px(w * 0.12)).bg(rgb(0x6e6656)).rounded_t(px(2.0)))
                        .child(div().w_full().h(px(w * 0.62)).bg(rgb(0x857b66)).rounded_b(px(2.0))),
                )
                .into_any_element();
        }
        let (label, color) = match e.thumb {
            ThumbState::Failed => ("!".to_string(), WARN),
            ThumbState::Pending | ThumbState::Ready => (if small { "" } else { "…" }.to_string(), DIM),
            ThumbState::None => (e.ext().to_uppercase().chars().take(8).collect(), DIM),
        };
        let size = if small { 8.0 } else { (px_size * 0.16).clamp(10.0, 26.0) };
        center.bg(rgb(0x202020)).text_color(rgb(color)).text_size(px(size)).child(label).into_any_element()
    }

    fn item(&self, rel: &str, id: usize, cx: &mut Context<Self>) -> Stateful<Div> {
        let on = self.selected.contains(rel);
        let r = rel.to_string();
        div()
            .id(id)
            .flex_none()
            .rounded(px(3.0))
            .when(on, |d| d.bg(rgb(SELECT)))
            .when(!on, |d| d.hover(|s| s.bg(rgb(HOVER))))
            .on_mouse_down(MouseButton::Left, cx.listener(move |m, e, w, cx| {
                cx.stop_propagation();
                w.focus(&m.focus, cx);
                m.press_item(&r, e, cx)
            }))
    }

    /// Asks for pictures of what is on screen, then one screen further in both directions.
    fn request(&mut self, vis: Range<usize>, size: f32, window: &mut Window) {
        let Some(o) = &self.open else { return };
        let big = size * window.scale_factor() > 128.0;
        let (n, len) = (self.items.len(), vis.len());
        let around = (vis.end..(vis.end + len).min(n)).chain(vis.start.saturating_sub(len)..vis.start);
        let (mut want, mut missing) = (vec![], 0);
        // The details panel shows its own, larger picture.
        if let Some(e) = self.anchor.as_ref().filter(|_| self.prefs.details_open).and_then(|a| self.entries.get(a)) {
            if e.thumb == ThumbState::Ready {
                want.push(Want { id: (e.key, true), path: o.project.thumb_path(e.key), rel: e.rel.clone() });
            }
        }
        for i in vis.clone().chain(around) {
            let Some(e) = self.entries.get(&self.items[i]) else { continue };
            let id = (e.key, big);
            if e.thumb == ThumbState::Ready && !self.images.has(id) {
                missing += vis.contains(&i) as usize;
                want.push(Want { id, path: o.project.thumb_path(e.key), rel: e.rel.clone() });
            } else if e.thumb == ThumbState::Pending && vis.contains(&i) {
                missing += 1;
            }
        }
        self.images.frame(want, window);
        if self.sent_visible != self.items[vis.clone()] {
            self.sent_visible = self.items[vis.clone()].to_vec();
            o.engine.set_visible(self.sent_visible.clone());
        }
        if missing == 0 && self.loaded && !self.ready_logged {
            self.ready_logged = true;
            window.on_next_frame(move |_, _| log(|| format!("ready: {} items on screen", vis.len())));
        }
    }

    fn tile_rows(&mut self, rows: Range<usize>, window: &mut Window, cx: &mut Context<Self>) -> Vec<Div> {
        let (cols, n, size, scale) = (self.columns(window), self.items.len(), self.prefs.tile_size, window.scale_factor());
        // The list also asks for a single row just to measure it: that is not what is on screen.
        if rows.len() > 1 || n <= cols {
            self.request((rows.start * cols).min(n)..(rows.end * cols).min(n), size, window);
        }
        rows.map(|r| {
            let mut row = div().flex().h(px(size + LABEL_H + GAP)).pl(px(GAP)).pt(px(GAP)).gap(px(GAP));
            for i in r * cols..((r + 1) * cols).min(n) {
                let Some(e) = self.entries.get(&self.items[i]).cloned() else { continue };
                let pic = self.picture(&e, size, scale);
                row = row.child(
                    self.item(&e.rel, i, cx)
                        .w(px(size))
                        .relative()
                        .child(div().size(px(size)).p(px(3.0)).child(pic))
                        .children(self.badges(&e.rel))
                        .child(text(e.name().to_string()).h(px(LABEL_H)).px(px(4.0)).text_size(px(11.0)).text_center()),
                );
            }
            row
        })
        .collect()
    }

    fn list_rows(&mut self, rows: Range<usize>, window: &mut Window, cx: &mut Context<Self>) -> Vec<Stateful<Div>> {
        if rows.len() > 1 || self.items.len() <= 1 {
            self.request(rows.clone(), ROW_H, window);
        }
        let scale = window.scale_factor();
        rows.filter_map(|i| {
            let e = self.entries.get(&self.items[i]).cloned()?;
            let pic = self.picture(&e, ROW_H - 4.0, scale);
            let size = if e.kind == Kind::Dir { String::new() } else { listing::file_size(e.size) };
            Some(
                self.item(&e.rel, i, cx)
                    .w_full()
                    .h(px(ROW_H))
                    .px(px(8.0))
                    .flex()
                    .items_center()
                    .gap(px(8.0))
                    .child(div().flex_none().size(px(ROW_H - 4.0)).child(pic))
                    .child(text(e.name().to_string()).flex_1().min_w_0())
                    .children(self.flat().then(|| {
                        let dir = e.rel.rsplit_once('/').map_or("", |(d, _)| d);
                        text(format!("/{dir}")).flex_1().min_w_0().text_color(rgb(DIM))
                    }))
                    .child(text(self.marks.tags(&e.rel).collect::<Vec<_>>().join(", ")).w(px(130.0)).flex_none().text_color(rgb(0x7f9fbc)))
                    .child(div().w(px(12.0)).flex_none().text_color(rgb(0xd0b060)).child(if self.marks.is_favorite(&e.rel) { "★" } else { "" }))
                    .child(text(e.ext().to_uppercase()).w(px(60.0)).flex_none().text_color(rgb(DIM)))
                    .child(text(summary(&e)).w(px(130.0)).flex_none().text_color(rgb(DIM)))
                    .child(text(size).w(px(80.0)).flex_none().text_right().text_color(rgb(DIM))),
            )
        })
        .collect()
    }

    fn pane(&mut self, window: &mut Window, cx: &mut Context<Self>) -> Div {
        let pane = div().flex_1().min_h_0().bg(rgb(BG));
        if self.open.is_none() {
            let hint = if self.opening > 0 && self.error.is_none() { "開いています…" } else { "プロジェクトのフォルダを選んでください" };
            return pane.flex().flex_col().gap(px(12.0)).items_center().justify_center().text_color(rgb(DIM)).child(hint).child(
                button("pick", "フォルダを開く…").text_color(rgb(TEXT)).on_click(cx.listener(|m, _, w, cx| m.pick_folder(w, cx))),
            );
        }
        if self.items.is_empty() {
            let hint = match (self.loaded, self.filter.active()) {
                (false, _) => "読み込み中…",
                (true, true) => "条件に合うファイルがありません",
                (true, false) => "このフォルダは空です",
            };
            let clear = self.filter.active().then(|| button("clear2", "条件をクリア").text_color(rgb(TEXT)).on_click(cx.listener(|m, _, _, cx| m.clear_filter(cx))));
            return pane.flex().flex_col().gap(px(12.0)).items_center().justify_center().text_color(rgb(DIM)).child(hint).children(clear);
        }
        let list = match self.prefs.view {
            ViewMode::Tile => {
                let rows = self.items.len().div_ceil(self.columns(window));
                uniform_list("tiles", rows, cx.processor(|m, r, w, cx| m.tile_rows(r, w, cx)))
            }
            ViewMode::List => uniform_list("list", self.items.len(), cx.processor(|m, r, w, cx| m.list_rows(r, w, cx))),
        };
        pane.child(list.track_scroll(&self.scroll).size_full()).on_mouse_down(
            MouseButton::Left,
            cx.listener(|m, _, _, cx| {
                m.selected.clear();
                m.menu = Menu::None;
                cx.notify();
            }),
        )
    }

    // ---- other panels ----

    fn tree_rows(&mut self, rows: Range<usize>, cx: &mut Context<Self>) -> Vec<Stateful<Div>> {
        rows.map(|i| {
            let r = &self.tree[i];
            let name = match (&self.open, r.rel.is_empty()) {
                (Some(o), true) => o.project.name.clone(),
                _ => r.rel.rsplit('/').next().unwrap_or_default().to_string(),
            };
            let (go, toggle) = (r.rel.clone(), r.rel.clone());
            let on = r.rel == self.prefs.folder;
            let mark = match (r.has_children && r.depth > 0, r.open) {
                (false, _) => "",
                (true, true) => "▾",
                (true, false) => "▸",
            };
            div()
                .id(("tree", i))
                .w_full()
                .h(px(22.0))
                .flex()
                .items_center()
                .pl(px(4.0 + r.depth as f32 * 12.0))
                .when(on, |d| d.bg(rgb(SELECT)))
                .when(!on, |d| d.hover(|s| s.bg(rgb(HOVER))))
                .child(div().id(("mark", i)).flex_none().w(px(16.0)).text_color(rgb(DIM)).child(mark).on_mouse_down(
                    MouseButton::Left,
                    cx.listener(move |m, _, _, cx| {
                        cx.stop_propagation();
                        if !m.expanded.remove(&toggle) {
                            m.expanded.insert(toggle.clone());
                        }
                        m.relist();
                        cx.notify();
                    }),
                ))
                .child(text(name).flex_1().min_w_0())
                .on_mouse_down(MouseButton::Left, cx.listener(move |m, _, _, cx| {
                    m.menu = Menu::None;
                    m.go(go.clone(), cx)
                }))
        })
        .collect()
    }

    fn details(&mut self, window: &Window, cx: &mut Context<Self>) -> Stateful<Div> {
        let tags = self.tag_panel(cx);
        let panel = div().id("details-panel").overflow_y_scroll().w(px(DETAILS_W)).flex_none().h_full().bg(rgb(PANEL)).border_l_1().border_color(rgb(LINE)).p(px(12.0));
        let panel = panel.flex().flex_col().gap(px(8.0));
        if self.selected.len() > 1 {
            let sum = self.selected.iter().filter_map(|r| self.entries.get(r)).map(|e| e.size).sum();
            return panel
                .child(format!("{} 個を選択中", self.selected.len()))
                .child(div().text_color(rgb(DIM)).child(format!("合計 {}", listing::file_size(sum))))
                .child(tags)
                .child(div().flex().child(button("copy", "パスをコピー").on_click(cx.listener(|m, _, _, cx| m.copy_paths(cx)))));
        }
        let sel = self.selected.first().and_then(|r| self.entries.get(r)).cloned();
        let (Some(e), Some(o)) = (sel, &self.open) else {
            return panel.text_color(rgb(DIM)).child("ファイルを選ぶと詳細を表示します");
        };
        let path = o.project.display_path(&e.rel, self.prefs.full_paths);
        let abs = o.project.abs(&e.rel);
        let rel = e.rel.clone();
        let locate = self.flat().then(|| button("locate", "このフォルダを開く").on_click(cx.listener(move |m, _, w, cx| m.show_in_folder(rel.clone(), w, cx))));
        let side = DETAILS_W - 24.0;
        let pic = self.picture(&e, side, window.scale_factor());
        let rows = facts(&e).into_iter().map(|(k, v)| {
            div().flex().gap(px(8.0)).child(div().w(px(84.0)).flex_none().text_color(rgb(DIM)).child(k)).child(div().flex_1().min_w_0().child(v))
        });
        panel
            .child(div().size(px(side)).flex_none().bg(rgb(BG)).child(pic))
            .child(div().text_size(px(14.0)).child(e.name().to_string()))
            .children(rows)
            .child(tags)
            .child(div().text_color(rgb(DIM)).text_size(px(11.0)).child(path))
            .child(
                div()
                    .flex()
                    .flex_wrap()
                    .gap(px(6.0))
                    .children(locate)
                    .child(button("copy", "パスをコピー").on_click(cx.listener(|m, _, _, cx| m.copy_paths(cx))))
                    .child(button("reveal", "エクスプローラーで表示").on_click(move |_, _, cx| cx.reveal_path(&abs))),
            )
    }

    fn top_bar(&self, cx: &mut Context<Self>) -> Div {
        let name = self.open.as_ref().map_or("プロジェクトなし".to_string(), |o| o.project.name.clone());
        let path = self.open.as_ref().map_or(String::new(), |o| o.project.display_path(&self.prefs.folder, self.prefs.full_paths));
        let mode = if self.prefs.full_paths { "フルパス" } else { "相対パス" };
        let view = if self.prefs.view == ViewMode::Tile { "リスト表示" } else { "タイル表示" };
        let panel = if self.prefs.details_open { "詳細を隠す" } else { "詳細を表示" };
        div()
            .h(px(36.0))
            .flex_none()
            .flex()
            .items_center()
            .gap(px(8.0))
            .px(px(8.0))
            .bg(rgb(BAR))
            .border_b_1()
            .border_color(rgb(LINE))
            .child(button("project", format!("{name} ▾")).max_w(px(TREE_W - 16.0)).truncate().on_click(cx.listener(|m, _, _, cx| {
                m.menu = if m.menu == Menu::Project { Menu::None } else { Menu::Project };
                cx.notify();
            })))
            .child(button("up", "↑").on_click(cx.listener(|m, _, _, cx| m.up(cx))))
            .child(self.star_button(cx))
            .child(text(path).flex_1().min_w_0().px(px(6.0)).py(px(2.0)).bg(rgb(BG)).rounded(px(3.0)))
            .child(button("mode", mode).on_click(cx.listener(|m, _, _, cx| {
                m.prefs.full_paths = !m.prefs.full_paths;
                cx.notify();
            })))
            .child(button("view", view).on_click(cx.listener(|m, _, _, cx| {
                m.prefs.view = if m.prefs.view == ViewMode::Tile { ViewMode::List } else { ViewMode::Tile };
                m.scroll.0.borrow().base_handle.set_offset(point(px(0.0), px(0.0)));
                cx.notify();
            })))
            .child(button("details", panel).on_click(cx.listener(|m, _, _, cx| {
                m.prefs.details_open = !m.prefs.details_open;
                cx.notify();
            })))
    }

    fn project_menu(&self, cx: &mut Context<Self>) -> impl IntoElement {
        let row = |id: usize, s: String| div().id(("recent", id)).px(px(10.0)).py(px(4.0)).hover(|s| s.bg(rgb(HOVER))).cursor_pointer().child(text(s));
        let recent = self.recent.roots.iter().enumerate().map(|(i, r)| {
            let r = r.clone();
            row(i + 1, r.to_string_lossy().into_owned()).on_click(cx.listener(move |m, _, w, cx| m.open_project(r.clone(), w, cx)))
        });
        deferred(
            div()
                .absolute()
                .top(px(36.0))
                .left(px(8.0))
                .w(px(420.0))
                .py(px(4.0))
                .occlude()
                .bg(rgb(BAR))
                .border_1()
                .border_color(rgb(0x4a4a4a))
                .rounded(px(4.0))
                .shadow_lg()
                .child(row(0, "フォルダを開く…".into()).on_click(cx.listener(|m, _, w, cx| m.pick_folder(w, cx))))
                .child(div().h(px(1.0)).my(px(4.0)).bg(rgb(0x4a4a4a)))
                .children(recent),
        )
    }

    fn status_bar(&self, cx: &mut Context<Self>) -> Div {
        let mut left = if self.filter.active() { format!("{} 件が一致", self.items.len()) } else { format!("{} 項目", self.items.len()) };
        if !self.selected.is_empty() {
            left += &format!("（{} 個を選択）", self.selected.len());
        }
        let t = (self.prefs.tile_size - MIN_TILE) / (MAX_TILE - MIN_TILE);
        let track = self.slider.clone();
        let slider = div()
            .id("slider")
            .w(px(130.0))
            .h(px(16.0))
            .flex_none()
            .relative()
            .cursor_pointer()
            .child(canvas(move |b, _, _| track.set(b), |_, _, _, _| {}).absolute().size_full())
            .child(div().absolute().top(px(7.0)).w_full().h(px(2.0)).bg(rgb(0x555555)))
            .child(div().absolute().top(px(3.0)).left(px(t * 120.0)).size(px(10.0)).rounded(px(5.0)).bg(rgb(0xb0b0b0)))
            .on_mouse_down(MouseButton::Left, cx.listener(|m, e: &MouseDownEvent, _, cx| {
                m.sliding = true;
                m.slide(e.position.x, cx);
            }));
        div()
            .h(px(26.0))
            .flex_none()
            .flex()
            .items_center()
            .gap(px(14.0))
            .px(px(10.0))
            .bg(rgb(BAR))
            .border_t_1()
            .border_color(rgb(LINE))
            .text_size(px(11.0))
            .child(div().flex_none().child(left))
            .when(self.pending > 0, |d| d.child(div().flex_none().text_color(rgb(DIM)).child(format!("サムネイル生成中: 残り {}", self.pending))))
            .child(match (&self.error, &self.note) {
                (Some(e), _) => text(e.clone()).flex_1().min_w_0().text_color(rgb(WARN)),
                (None, Some(n)) => text(n.clone()).flex_1().min_w_0().text_color(rgb(DIM)),
                _ => div().flex_1(),
            })
            .when(self.prefs.view == ViewMode::Tile, |d| d.child(slider))
    }
}

/// Clears GPUI's idea of a held button: the drag loop consumed the real release.
fn release_mouse(hwnd: isize) {
    use windows::Win32::Foundation::{HWND, LPARAM, WPARAM};
    use windows::Win32::UI::WindowsAndMessaging::{PostMessageW, WM_LBUTTONUP};
    let _ = unsafe { PostMessageW(Some(HWND(hwnd as *mut _)), WM_LBUTTONUP, WPARAM(0), LPARAM(-1)) };
}

fn summary(e: &Entry) -> String {
    match (e.meta.width, e.meta.height, e.meta.triangles) {
        (Some(w), Some(h), _) => format!("{w} × {h}"),
        (_, _, Some(t)) => format!("{} 三角形", listing::thousands(t)),
        _ => String::new(),
    }
}

fn facts(e: &Entry) -> Vec<(&'static str, String)> {
    let mut v = vec![];
    if e.kind == Kind::Dir {
        return vec![("種類", "フォルダ".into())];
    }
    v.push(("種類", e.ext().to_uppercase()));
    v.push(("サイズ", listing::file_size(e.size)));
    let m = &e.meta;
    if let (Some(w), Some(h)) = (m.width, m.height) {
        v.push(("解像度", format!("{w} × {h}")));
    }
    if let (Some(b), Some(c)) = (m.bits, m.channels) {
        v.push(("ビット深度", format!("{b} bit{} × {c} ch", if m.float { " float" } else { "" })));
    }
    if let Some(t) = m.triangles {
        v.push(("三角形", listing::thousands(t)));
    }
    if let Some(n) = m.vertices {
        v.push(("頂点", listing::thousands(n)));
    }
    if let Some(p) = m.parts {
        v.push(("メッシュ数", p.to_string()));
    }
    v.push(("更新日時", local_time(e.mtime)));
    if let Some(err) = &m.error {
        v.push(("エラー", err.clone()));
    }
    v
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

impl Render for Main {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        if let Some(t) = self.typed.take() {
            window.on_next_frame(move |_, _| log(|| format!("result shown after {:.0} ms", t.elapsed().as_secs_f64() * 1e3)));
        }
        let pane = self.pane(window, cx);
        let details = (self.prefs.details_open && self.open.is_some()).then(|| self.details(window, cx));
        let quick = self.quick.is_open().then(|| self.quick_panel(window, cx));
        let tree = uniform_list("tree", if self.open.is_some() { self.tree.len() } else { 0 }, cx.processor(|m, r, _, cx| m.tree_rows(r, cx)));
        div()
            .size_full()
            .relative()
            .flex()
            .flex_col()
            .bg(rgb(BG))
            .text_color(rgb(TEXT))
            .text_size(px(12.0))
            .font_family("Yu Gothic UI")
            .track_focus(&self.focus)
            .on_key_down(cx.listener(|m, e, w, cx| m.key(e, w, cx)))
            .on_mouse_move(cx.listener(|m, e, _, cx| m.mouse_move(e, cx)))
            .on_mouse_up(MouseButton::Left, cx.listener(|m, _, _, cx| m.mouse_up(cx)))
            .child(self.top_bar(cx))
            .children(self.open.is_some().then(|| self.find_bar(cx)))
            .child(
                div()
                    .flex_1()
                    .min_h_0()
                    .flex()
                    .child(div().w(px(TREE_W)).flex_none().h_full().bg(rgb(PANEL)).border_r_1().border_color(rgb(LINE)).flex().flex_col().children(self.open.is_some().then(|| self.favorites_panel(cx))).child(div().flex_1().min_h_0().child(tree.size_full())))
                    .child(div().flex_1().min_w_0().h_full().flex().flex_col().child(pane))
                    .children(details),
            )
            .child(self.status_bar(cx))
            .when(self.menu == Menu::Project, |d| d.child(self.project_menu(cx)))
            .children(quick)
    }
}
