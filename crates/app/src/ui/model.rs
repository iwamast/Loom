//! The window of a model: a frame of our own around what the `loom-viewer` process draws. Each window has a process of
//! its own, which ends with it. Nothing can be drawn on top of the picture, so everything else sits around it.
use super::light::{Changed, LightPanel, unread};
use super::frame::{button, icon_button, text, window_button};
use super::panel::{Hint, Tab, check, dot, joined, keyed, segment};
use super::play::Playing;
use super::*;
use crate::listing::fill;
use super::kits::{Kit, Mats, bases};
use super::skins::{Asked, Near, Skin, Sought, seek};
use crate::pictures::Found;
use loom_viewer::{Client, Cmd, Event as ViewerEvent, Info, Look, Paint, Stage, View};
use windows::Win32::Foundation::HWND;
use windows::Win32::UI::WindowsAndMessaging::*;

/// At most so many at a time; one more model takes the place of the one in the newest window.
const WINDOWS: usize = 1;
/// Clicks that belong to the double click that opened the window do nothing in it.
const QUIET: Duration = Duration::from_millis(500);
/// The model before stays up this long before a message takes its place.
const PATIENCE: Duration = Duration::from_millis(150);
const SIZE: (f32, f32) = (1200.0, 800.0);
/// In windows narrower than this, the row above the picture says less.
const ROOM: f32 = 800.0;
/// And in windows narrower than this, it takes two rows.
const TWO_ROWS: f32 = 700.0;

/// What a window is told about a file.
#[derive(Clone, Debug, PartialEq)]
pub(super) struct Item {
    pub rel: String,
    pub path: PathBuf,
    pub key: u64,
    pub online: bool,
    /// Where it is, as the list shows it.
    pub folder: String,
    pub size: u64,
    pub mtime: i64,
}

#[derive(Debug, PartialEq)]
enum Load {
    Waiting,
    Done,
    Failed(String),
    /// Looking at it would download it: that is for the user to say.
    Online,
}

pub(super) struct ModelWindow {
    pub main: WeakEntity<Main>,
    /// Of the main window.
    home: AnyWindowHandle,
    pub focus: FocusHandle,
    hwnd: isize,
    pub item: Item,
    /// The models that were in the list it was opened from.
    pub list: Vec<String>,
    load: Load,
    pub info: Option<Info>,
    /// The same file is read once more; what is seen of it stays.
    again: bool,
    /// Said until the next model.
    note: Option<String>,
    pub stage: Stage,
    sent: Option<Stage>,
    help: bool,
    pub light: Entity<LightPanel>,
    /// Whether the panel beside the picture is open, and which of its tabs.
    pub panel: bool,
    pub tab: Tab,
    pub playing: Playing,
    /// For each collision: whether it has a hole, and whether it is dented.
    pub flaws: Vec<(bool, bool)>,
    /// Of which trouble the names are listed.
    pub named: Option<&'static str>,
    /// About what is pointed at. Next to the picture a help text would lie below it, so it is said beside the name.
    pub hint: Option<SharedString>,
    /// The same in the panel, where there is room below: which one, and whether the mouse has rested long enough.
    pub tipped: Option<((&'static str, usize), bool)>,
    pub sought: Sought,
    pub asked_of: Asked,
    pub mats: Mats,
    /// A list of it that the press of now has closed.
    pub menu_shut: Option<(usize, usize)>,
    /// The last search for pictures.
    search: u64,
    viewer: Option<Client>,
    _events: Option<Task<()>>,
    child: isize,
    /// Where the child window was last put, in physical pixels.
    placed: Rc<Cell<[i32; 4]>>,
    seq: u64,
    since: std::time::Instant,
    /// When it was asked for from outside.
    asked: std::time::Instant,
}

impl Main {
    fn model_item(&self, rel: &str) -> Option<Item> {
        let (e, o) = (self.entry(rel)?, self.open.as_ref()?);
        let at = o.project.display_path(&e.rel, false);
        let folder = at.rfind(['/', '\\']).map_or("", |i| &at[..i.max(1)]).to_string();
        Some(Item { rel: e.rel.clone(), path: o.project.abs(&e.rel), key: e.key, online: e.online, folder, size: e.size, mtime: e.mtime })
    }

    /// Shows a model in a window of its own.
    pub(super) fn open_model(&mut self, rel: &str, cx: &mut Context<Self>) {
        let Some(item) = self.model_item(rel) else { return };
        self.note_opened(rel);
        self.close_quick(cx);
        let mut list: Vec<String> = self.tabs.cur().items.iter().filter(|r| self.entry(r).is_some_and(|e| e.kind == Kind::Mesh)).cloned().collect();
        if !list.contains(&item.rel) {
            list = vec![item.rel.clone()]; // from elsewhere: it has no neighbours
        }
        self.models.retain(|h| h.read_with(cx, |_, _| ()).is_ok());
        if let Some(h) = self.models.last().filter(|_| self.models.len() >= WINDOWS) {
            let _ = h.update(cx, |w, window, cx| {
                w.list = list;
                w.asked = std::time::Instant::now();
                w.show(item, false, window, cx);
                window.activate_window();
            });
            return;
        }
        // A window is on its way: it is to show this one instead.
        if self.models.len() + 1 >= WINDOWS && self.coming.is_some() {
            self.coming = Some((item, list));
            return;
        }
        let (main, home) = (cx.entity().downgrade(), self.home);
        self.coming = Some((item.clone(), list.clone()));
        let paint = self.paint_of_models();
        let l = &self.layout;
        let look = Stage { paint, bones: l.bones, loops: l.loops, speed: l.speed, ..Default::default() };
        let start = self.open.as_ref().map(|o| (look.clone(), o.project.root.clone(), o.project.shared.viewer_light.clone().unwrap_or_default())).unwrap_or_default();
        let panel = (l.model_panel, Tab::named(l.model_tab.as_deref()));
        let options = WindowOptions {
            window_bounds: Some(crate::place(self.layout.model, SIZE, cx)),
            window_min_size: Some(size(px(720.0), px(420.0))),
            titlebar: Some(TitlebarOptions { title: Some("Loom".into()), appears_transparent: true, ..Default::default() }),
            ..Default::default()
        };
        let opening = cx.open_window(options, move |window, cx| cx.new(|cx| ModelWindow::new(main, home, item, list, start, panel, window, cx)));
        cx.spawn(async move |this, cx| {
            let r = opening.await;
            let new = r.as_ref().ok().copied();
            let kept = this.update(cx, |m, cx| {
                let wanted = m.coming.take();
                match (r, wanted) {
                    (Err(e), _) => m.error = Some(format!("3D ビューアを開けません: {e:#}")),
                    // Another project was opened meanwhile.
                    (Ok(_), None) => return false,
                    (Ok(h), Some((item, list))) => {
                        m.models.push(h);
                        let _ = h.update(cx, |w, window, cx| {
                            if w.item != item {
                                w.list = list;
                                w.show(item, false, window, cx);
                            }
                        });
                    }
                }
                cx.notify();
                true
            });
            if let (Some(h), false) = (new, kept.unwrap_or(false)) {
                let _ = h.update(cx, |_, window, _| window.remove_window());
            }
        })
        .detach();
    }

    /// Follows changes on disk.
    pub(super) fn sync_models(&mut self, cx: &mut Context<Self>) {
        for h in self.models.clone() {
            let Ok((rel, near, kits)) = h.update(cx, |w, _, _| { // reading one that is being closed would panic
                let i = w.info.as_ref();
                (w.item.rel.clone(), i.map(|i| self.near(&w.item.rel, i)).unwrap_or_default(), i.map(|i| self.kits(&bases(i, &w.sought))).unwrap_or_default())
            }) else { continue };
            let now = self.model_item(&rel);
            let _ = h.update(cx, |w, window, cx| w.follow(now, near, kits, window, cx));
        }
    }

    pub(super) fn redraw_models(&self, cx: &mut Context<Self>) {
        for h in &self.models {
            let _ = h.update(cx, |_, _, cx| cx.notify());
        }
    }

    pub(super) fn close_models(&mut self, cx: &mut App) {
        self.coming = None;
        for h in std::mem::take(&mut self.models) {
            let _ = h.update(cx, |_, window, _| window.remove_window());
        }
    }

    /// The list shows which model the window went on to, unless the user is doing something else there.
    fn point_at(&mut self, rel: &str, window: &Window, cx: &mut Context<Self>) {
        let Some(i) = self.tabs.cur().items.iter().position(|r| r == rel) else { return };
        if self.quick.is_open() || self.files_hidden() || !self.dialogs.is_empty() || self.context.is_some() || self.files.renaming.is_some() || self.typing(window, cx) {
            return;
        }
        let v = self.tabs.cur_mut();
        (v.selected, v.anchor) = ([rel.to_string()].into(), Some(rel.into()));
        let row = if v.p.view == ViewMode::Tile { i / self.columns(window) } else { i };
        self.tabs.cur().scroll.scroll_to_item(row, ScrollStrategy::Nearest);
        cx.notify();
    }
}

impl ModelWindow {
    fn new(main: WeakEntity<Main>, home: AnyWindowHandle, item: Item, list: Vec<String>, (look, root, saved): (Stage, PathBuf, loom_catalog::ModelLight), (panel, tab): (bool, Tab), window: &mut Window, cx: &mut Context<Self>) -> Self {
        let hwnd = match HasWindowHandle::window_handle(window).map(|h| h.as_raw()) {
            Ok(RawWindowHandle::Win32(h)) => h.hwnd.get(),
            _ => 0,
        };
        // GPUI asks for a picture with every refresh of the screen, and without this the window of the viewer is asked, too.
        if hwnd != 0 {
            let h = HWND(hwnd as *mut _);
            unsafe { SetWindowLongPtrW(h, GWL_STYLE, GetWindowLongPtrW(h, GWL_STYLE) | WS_CLIPCHILDREN.0 as isize) };
        }
        let focus = cx.focus_handle();
        window.focus(&focus, cx);
        cx.on_focus_lost(window, |m, w, cx| w.focus(&m.focus, cx)).detach();
        cx.observe_window_bounds(window, |m, w, cx| {
            let b = match w.window_bounds() {
                WindowBounds::Windowed(b) => saved_bounds(b, false),
                WindowBounds::Maximized(b) | WindowBounds::Fullscreen(b) => saved_bounds(b, true),
            };
            let main = m.main.clone();
            cx.defer(move |cx| drop(main.update(cx, |m, _| m.layout.model = Some(b))));
        })
        .detach();
        let light = cx.new(|cx| LightPanel::new(main.clone(), root, saved, true, cx));
        cx.subscribe(&light, |m, p, _: &Changed, cx| {
            m.stage.light = p.read(cx).light();
            m.tell_stage();
            cx.notify();
        })
        .detach();
        let stage = Stage { light: light.read(cx).light(), ..look };
        let mut w = Self {
            light, panel, tab, playing: Default::default(), flaws: vec![], named: None, hint: None, tipped: None, sought: Default::default(), asked_of: Default::default(), mats: Default::default(), menu_shut: None, search: 0,
            main, home, focus, hwnd, item: item.clone(), list, load: Load::Waiting, info: None, again: false, note: None, stage, sent: None, help: false,
            viewer: None, _events: None, child: 0, placed: Default::default(), seq: 0, since: std::time::Instant::now(), asked: std::time::Instant::now(),
        };
        w.show(item, false, window, cx);
        w
    }

    fn visible(&self, on: bool) {
        if self.child != 0 {
            // Asynchronous: never wait for the other process.
            let _ = unsafe { ShowWindowAsync(HWND(self.child as *mut _), if on { SW_SHOWNA } else { SW_HIDE }) };
        }
    }

    pub(super) fn send(&mut self, c: &Cmd) {
        if let Some(Err(e)) = self.viewer.as_mut().map(|v| v.send(c)) {
            log(|| format!("model viewer: {e:#}")); // an Exited event follows
        }
    }

    fn start(&mut self, cx: &mut Context<Self>) -> anyhow::Result<()> {
        // Tests see what would be shown, not a real window.
        if self.viewer.is_some() || cfg!(test) {
            return Ok(());
        }
        let exe = std::env::current_exe()?.with_file_name("loom-viewer.exe");
        let (tx, mut rx) = unbounded();
        let v = Client::spawn(&exe, self.hwnd, move |e| drop(tx.unbounded_send(e)))?;
        log(|| format!("model viewer started pid={}", v.id()));
        self.viewer = Some(v);
        self.sent = None;
        self.tell_stage();
        self._events = Some(cx.spawn(async move |this, cx| {
            while let Some(e) = rx.next().await {
                let r = this.update(cx, |m, cx| {
                    m.hear(e, cx);
                    cx.notify();
                });
                if r.is_err() {
                    break;
                }
            }
        }));
        Ok(())
    }

    /// With the colours and the font of now.
    fn tell_stage(&mut self) {
        let t = th();
        (self.stage.ground, self.stage.ink, self.stage.font) = (t.quick, crate::theme::mix(t.quick, t.faint, 0.55), t.font.family.to_string());
        if self.sent.as_ref() != Some(&self.stage) {
            let now = self.stage.clone();
            self.send(&Cmd::Stage(now.clone()));
            self.sent = Some(now);
        }
    }

    /// `keep` leaves the camera as it is, and what is seen until the new one is there.
    pub(super) fn show(&mut self, item: Item, keep: bool, window: &mut Window, cx: &mut Context<Self>) {
        self.seq += 1;
        let (seq, path) = (self.seq, item.path.clone());
        let name = path.file_name().map_or(String::new(), |n| n.to_string_lossy().into_owned());
        window.set_window_title(&format!("{name} - Loom"));
        self.since = std::time::Instant::now();
        (self.hint, self.tipped) = (None, None);
        self.again = keep && self.load == Load::Done;
        self.note = None;
        let online = item.online;
        self.item = item;
        self.asked_of = Default::default();
        if !self.again {
            (self.load, self.info) = (Load::Waiting, None);
            // What is said about collisions may come before the model itself.
            (self.sought, self.flaws) = (Default::default(), vec![]);
            self.search += 1;
            self.mats.another_model();
        }
        if online {
            self.load = Load::Online;
            self.visible(false);
            self.send(&Cmd::Close);
        } else if let Err(e) = self.start(cx) {
            self.load = Load::Failed(fill(words::NO_PROCESS, &[&format!("{e:#}")]));
        } else {
            self.send(&Cmd::Open { seq, path, keep, page: 0 });
            cx.spawn(async move |this, cx| {
                cx.background_executor().timer(PATIENCE).await;
                let _ = this.update(cx, |m, _| {
                    if m.seq == seq && m.load == Load::Waiting {
                        m.visible(false);
                    }
                });
            })
            .detach();
        }
        cx.notify();
    }

    fn hear(&mut self, e: ViewerEvent, cx: &mut Context<Self>) {
        match e {
            ViewerEvent::Texture { seq, n, error } => {
                if let Some(e) = &error {
                    log(|| format!("texture {n} failed: {e}"));
                }
                let error = error.map(|e| unread(&e));
                if let Some(s) = self.sought.told(n).filter(|_| seq == self.seq) {
                    (s.done, s.error) = (true, error);
                    if self.reading().is_none() {
                        log(|| format!("textures of {} in {} ms", self.item.rel, self.since.elapsed().as_millis()));
                    }
                }
            }
            ViewerEvent::Tones { path, tones } => self.asked_of.hear(path, tones.map_err(|e| unread(&e))),
            ViewerEvent::Frame { seq, .. } => if seq == self.seq {
                self.frame_seen(e);
            },
            ViewerEvent::Turned(deg) => {
                // The viewer knows already.
                self.stage.light.turn = deg;
                if let Some(s) = &mut self.sent {
                    s.light.turn = deg;
                }
                self.light.update(cx, |p, cx| p.turned(deg, cx));
            }
            ViewerEvent::Panorama { image, strip } => {
                log(|| format!("panorama {}", image.display()));
                self.light.update(cx, |p, cx| p.seen(image, &strip, cx));
            }
            ViewerEvent::NoPanorama { image, error } => self.light.update(cx, |p, cx| p.unseen(&image, error, cx)),
            e => {
                let new = matches!(e, ViewerEvent::Loaded { .. });
                self.event(e);
                if new {
                    self.find_skins(cx);
                }
            }
        }
    }

    fn event(&mut self, e: ViewerEvent) {
        match e {
            ViewerEvent::Ready { hwnd } => {
                self.child = hwnd;
                self.placed.set([0; 4]);
            }
            ViewerEvent::Loaded { seq, info } if seq == self.seq => {
                log(|| format!("model {} in {} ms", self.item.rel, self.since.elapsed().as_millis()));
                // Another model begins with its first level of detail, and so does the same one without that level.
                if !self.again || !info.lods.iter().any(|l| l.level == self.stage.lod) {
                    self.stage.lod = 0;
                }
                self.info = Some(info);
                self.tell_stage();
                self.takes_came(self.again);
                (self.load, self.again) = (Load::Done, false);
                self.visible(true);
            }
            ViewerEvent::Flaws { seq, flaws } if seq == self.seq => self.flaws = flaws,
            ViewerEvent::Failed { seq, error, busy, .. } if seq == self.seq => {
                log(|| format!("model {} failed: {error}", self.item.rel));
                // When the other program finishes writing, the change itself opens the file again.
                let why = if busy { words::BUSY.to_string() } else { error };
                if std::mem::take(&mut self.again) {
                    self.note = Some(fill(words::NOT_RELOADED, &[&why]));
                } else {
                    self.load = Load::Failed(why);
                    self.visible(false);
                }
            }
            ViewerEvent::Speed(v) => self.note = Some(fill(words::FLY_SPEED, &[&if v < 10.0 { format!("{v:.1}") } else { format!("{v:.0}") }])),
            ViewerEvent::Exited => {
                log(|| "model viewer exited".into());
                (self.viewer, self.child, self.sent, self.again) = (None, 0, None, false);
                self.load = Load::Failed(words::PROCESS_ENDED.into());
            }
            _ => {}
        }
    }

    fn follow(&mut self, now: Option<Item>, near: Near, kits: Vec<Option<Kit>>, window: &mut Window, cx: &mut Context<Self>) {
        match now {
            Some(i) if i.key != self.item.key => self.show(i, true, window, cx),
            Some(i) if i.online != self.item.online && self.load == Load::Online => self.show(i, false, window, cx),
            Some(_) if near != self.sought.near => self.find_skins_in(near, cx),
            Some(_) if kits != self.sought.kits => self.take_kits(kits, cx),
            Some(_) => {}
            None => {
                self.note = Some(words::GONE.into());
                cx.notify();
            }
        }
    }

    fn find_skins(&mut self, cx: &mut Context<Self>) {
        let near = self.info.as_ref().and_then(|i| self.main.read_with(cx, |m, _| m.near(&self.item.rel, i)).ok()).unwrap_or_default();
        self.find_skins_in(near, cx);
    }

    pub(super) fn root(&self, cx: &App) -> PathBuf {
        self.light.read(cx).root().to_path_buf()
    }

    /// What belongs to the pictures of the materials, as the list has it now.
    pub(super) fn find_kits(&mut self, cx: &mut Context<Self>) {
        let bases = self.info.as_ref().map(|i| bases(i, &self.sought)).unwrap_or_default();
        let kits = self.main.read_with(cx, |m, _| m.kits(&bases)).unwrap_or_default();
        self.take_kits(kits, cx);
    }

    fn take_kits(&mut self, kits: Vec<Option<Kit>>, cx: &mut Context<Self>) {
        self.sought.kits = kits;
        self.dress();
        cx.notify();
    }

    /// Has the viewer read the pictures, if they are to be seen.
    pub(super) fn dress(&mut self) {
        if self.stage.paint == Paint::Materials && self.load == Load::Done {
            let c = self.sought.textures(self.seq, &self.mats.said(&self.item.rel));
            self.send(&c);
        }
    }

    /// Looks for the pictures of the materials, and has the viewer read them if they are to be seen.
    fn find_skins_in(&mut self, near: Near, cx: &mut Context<Self>) {
        self.search += 1;
        // So that it is not looked for again as long as nothing changes.
        self.sought.near = near.clone();
        let Some(i) = self.info.clone().filter(|_| self.load == Load::Done) else { return };
        let (search, seq, root) = (self.search, self.seq, self.root(cx));
        let (path, rel) = (self.item.path.clone(), self.item.rel.clone());
        let job = cx.background_executor().spawn(async move { seek(&root, &path, &rel, &i, near) });
        cx.spawn(async move |this, cx| {
            let found = job.await;
            let _ = this.update(cx, |m, cx| if (m.search, m.seq) == (search, seq) {
                m.sought = found;
                m.find_kits(cx);
            });
        })
        .detach();
    }

    /// Unfolds what is in a picture, or folds it.
    pub(super) fn ask(&mut self, p: PathBuf, cx: &mut Context<Self>) {
        if let Some(c) = self.asked_of.turn(p) {
            self.send(&c);
        }
        cx.notify();
    }

    /// How many pictures are there, and how many there will be, while some are on their way.
    fn reading(&self) -> Option<(usize, usize)> {
        let v: Vec<bool> = self.sought.all().filter(|s| s.used && s.file().is_some() && self.stage.paint == Paint::Materials).map(|s| s.done).collect();
        v.contains(&false).then(|| (v.iter().filter(|d| **d).count(), v.len()))
    }

    /// What the surface looks like, remembered for the next window.
    pub(super) fn paint(&mut self, p: Paint, cx: &mut Context<Self>) {
        self.change(|s| (s.look, s.paint) = (Look::Lit, p), cx);
        self.find_skins(cx);
        let _ = self.main.update(cx, |m, _| m.keep_paint(p));
    }

    pub(super) fn colored(&self) -> bool {
        self.info.as_ref().is_some_and(|i| i.colors)
    }

    /// What is wrong with pictures, with their names.
    pub(super) fn lacking(&self) -> Vec<(&'static str, Vec<String>)> {
        let seen = self.stage.paint == Paint::Materials;
        let of = |f: &dyn Fn(&Skin) -> Option<String>| self.sought.all().filter(|s| seen && s.used).filter_map(f).collect::<Vec<_>>();
        let all = vec![
            (words::MISSING, of(&|s| (s.found == Found::Missing).then(|| s.name.clone()))),
            (words::UNREADABLE, of(&|s| s.error.as_ref().map(|e| fill(words::NAME_AND_WHY, &[&s.name, e])))),
            (words::ONLINE, of(&|s| matches!(s.found, Found::Online(_)).then(|| s.name.clone()))),
            (words::OUTSIDE, of(&|s| if let Found::Outside(p) = &s.found { Some(p.display().to_string()) } else { None })),
        ];
        all.into_iter().filter(|t| !t.1.is_empty()).collect()
    }

    /// Like `change`, for what stays so the next time.
    pub(super) fn keep(&mut self, f: impl FnOnce(&mut Stage), cx: &mut Context<Self>) {
        self.change(f, cx);
        let st = &self.stage;
        let (loops, speed, bones) = (st.loops, st.speed, st.bones);
        let _ = self.main.update(cx, |m, _| (m.layout.loops, m.layout.speed, m.layout.bones) = (loops, speed, bones));
    }

    pub(super) fn done(&self) -> bool {
        self.load == Load::Done
    }

    pub(super) fn helping(&self) -> bool {
        self.help
    }

    pub(super) fn close_help(&mut self) {
        self.help = false;
    }

    pub(super) fn list_takes(&mut self, cx: &mut Context<Self>) {
        (self.playing.listed, self.help) = (!self.playing.listed || self.help, false);
        cx.notify();
    }

    pub(super) fn change(&mut self, f: impl FnOnce(&mut Stage), cx: &mut Context<Self>) {
        f(&mut self.stage);
        self.tell_stage();
        cx.notify();
    }

    pub(super) fn step(&mut self, by: isize, window: &mut Window, cx: &mut Context<Self>) {
        let Some(mut i) = self.list.iter().position(|r| *r == self.item.rel) else { return };
        let found = loop {
            let Some(rel) = i.checked_add_signed(by).and_then(|n| self.list.get(n)) else { return };
            i = i.wrapping_add_signed(by);
            // It may be gone by now.
            if let Some(item) = self.main.read_with(cx, |m, _| m.model_item(rel)).ok().flatten() {
                break item;
            }
        };
        let rel = found.rel.clone();
        self.show(found, false, window, cx);
        let main = self.main.clone();
        let _ = self.home.update(cx, |_, window, cx| main.update(cx, |m, cx| m.point_at(&rel, window, cx)));
    }

    fn fetch(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let rel = self.item.rel.clone();
        let _ = self.main.update(cx, |m, _| m.outside.fetch(&rel));
        self.show(Item { online: false, ..self.item.clone() }, false, window, cx);
    }

    /// W, A, S, D, Q and E stay free: they fly while the right button is down.
    fn key(&mut self, e: &KeyDownEvent, window: &mut Window, cx: &mut Context<Self>) {
        if self.key_in_mats(e, window, cx) {
            return;
        }
        let k = &e.keystroke;
        if k.modifiers.control || k.modifiers.alt || k.modifiers.platform {
            return;
        }
        match k.key.as_str() {
            "left" => self.step(-1, window, cx),
            "right" => self.step(1, window, cx),
            "," => self.frame_by(-1, cx),
            "." => self.frame_by(1, cx),
            _ if e.is_held => {}
            "space" => self.play_or_stop(cx),
            "escape" if self.help => self.toggle_help(cx),
            "escape" => window.remove_window(),
            "f1" => self.toggle_help(cx),
            "f" => self.send(&Cmd::Fit),
            "1" => self.paint(Paint::Clay, cx),
            "2" => self.change(|s| s.wire = !s.wire, cx),
            "3" => self.change(|s| s.look = Look::Uv, cx),
            "4" => self.change(|s| s.view = View::Persp, cx),
            "5" => self.change(|s| s.view = View::Top, cx),
            "6" => self.change(|s| s.view = View::Front, cx),
            "7" => self.change(|s| s.view = View::Side, cx),
            "g" => self.change(|s| s.grid = !s.grid, cx),
            "n" => self.change(|s| s.numbers = !s.numbers, cx),
            "h" => self.change(|s| s.person = !s.person, cx),
            _ => {}
        }
    }

    fn toggle_help(&mut self, cx: &mut Context<Self>) {
        self.help = !self.help;
        cx.notify();
    }

    fn title(&self, window: &Window) -> Div {
        let t = th();
        let name = self.item.path.file_name().map_or(String::new(), |n| n.to_string_lossy().into_owned());
        div().flex_none().h(s(32.0)).flex().items_center().bg(t.sheer(t.title, 0.18)).border_b_1().border_color(rgb(t.edge)).window_control_area(WindowControlArea::Drag)
            .child(div().flex_none().pl(s(12.0)).pr(s(8.0)).child(logo(16.0, window)))
            .child(text(name).min_w(s(80.0)).font_weight(FontWeight::SEMIBOLD).text_color(rgb(t.strong)))
            .child(div().flex_1().min_w_0().flex().gap(s(12.0)).pl(s(14.0)).pr(s(8.0)).overflow_hidden().text_size(s(t.size_small)).children(self.said().into_iter().map(|(n, warn)| if warn { text(n).min_w_0().text_color(rgb(t.warn)) } else { text(n).min_w_0().quiet(t.faint) })))
            .child(window_button("minimize", WindowControlArea::Min, t.hover))
            .child(window_button(if window.is_maximized() { "restore" } else { "maximize" }, WindowControlArea::Max, t.hover))
            .child(window_button("close", WindowControlArea::Close, t.close))
    }

    /// For now, beside the name: what is pointed at, or what happens; and whether it is a warning.
    fn said(&self) -> Vec<(String, bool)> {
        if let Some(h) = &self.hint {
            return vec![(h.to_string(), false)];
        }
        let reading = self.reading().map(|(n, all)| (fill(words::TEXTURES_LOADING, &[&n, &all]), false));
        let flat = self.stage.look == Look::Uv && self.info.as_ref().is_some_and(|i| i.uv_sets == 0);
        let note = if self.again { Some((words::RELOADING.into(), false)) } else if flat { Some((words::NO_UV.into(), true)) } else { self.note.clone().map(|n| (n, true)) };
        note.into_iter().chain(reading).collect()
    }

    /// Above the picture: what is on the surface, and at the right what goes on top of it and everything else.
    fn tools(&self, window: &Window, cx: &mut Context<Self>) -> Div {
        let (t, st) = (th(), &self.stage);
        let wide = f32::from(window.viewport_size().width) / t.scale;
        let (slim, two) = (wide < ROOM, wide < TWO_ROWS);
        let row = || div().flex_none().max_w_full().flex().items_center();
        let info = self.info.as_ref();
        let solid = st.look == Look::Lit;
        // Without colours a model is plain, and the next one that has some shows them again.
        let bare = info.is_some() && !self.colored();
        let now = |p: Paint| solid && if p == Paint::Clay { st.paint == p || st.paint == Paint::Colors && bare } else { st.paint == p && !(p == Paint::Colors && bare) };
        let part = |id: &'static str, word: &'static str, on: bool, off: bool| {
            let (d, on) = segment(id, word, on, off);
            (d.when(slim, |d| d.px(s(5.0))).debug_selector(move || id.into()), on)
        };
        let mut looks = vec![];
        for (id, word, paint) in panel::paints(slim) {
            let key = if paint == Paint::Clay { "1" } else { "" };
            let off = paint == Paint::Colors && bare;
            let (d, on) = part(id, word, now(paint), off);
            let d = if off { d.hint(words::NO_COLORS, cx) } else { d.on_click(cx.listener(move |m, _, _, cx| m.paint(paint, cx))) };
            looks.push((if key.is_empty() { d } else { d.hint(keyed(word, key), cx) }, on));
        }
        let (uv, on) = part("uv", words::UV, !solid, false);
        looks.push((uv.hint(keyed(words::UV, "3"), cx).on_click(cx.listener(|m, _, _, cx| m.change(|s| s.look = Look::Uv, cx))), on));
        let over = row().gap(s(4.0)).when(!solid, |d| d.opacity(0.4))
            .child(check("wire", words::WIRE, st.wire).debug_selector(|| "wire".into()).hint(keyed(words::WIRE, "2"), cx).on_click(cx.listener(|m, _, _, cx| m.change(|s| s.wire = !s.wire, cx))))
            .child(match info.map(|i| (i.bones, i.triangles + i.curves as u64 + i.points)) {
                // Without a mesh there is nothing else to see.
                Some((1.., 0)) => check("bones", words::BONES, true).opacity(0.4).hint(words::ONLY_BONES, cx),
                Some((1.., _)) => check("bones", words::BONES, st.bones).on_click(cx.listener(|m, _, _, cx| m.keep(|s| s.bones = !s.bones, cx))),
                i => check("bones", words::BONES, false).opacity(0.4).when(i.is_some(), |b| b.hint(words::NO_BONES, cx)),
            }.debug_selector(|| "bones".into()));
        let at = self.list.iter().position(|r| *r == self.item.rel);
        let place = at.filter(|_| self.list.len() > 1 && !slim).map(|i| fill(words::PLACE, &[&(i + 1), &self.list.len()]));
        // As wide for every number, as the boxes are at its left.
        let digits = self.list.len().to_string().len();
        let arrow = |id: &'static str, name, word, key, by: isize, cx: &mut Context<Self>| {
            let more = at.and_then(|i| i.checked_add_signed(by)).is_some_and(|i| i < self.list.len());
            icon_button(id, name, "", false).debug_selector(move || id.into()).hint(keyed(word, key), cx).when(!more, |b| b.opacity(0.35)).on_click(cx.listener(move |m, _, w, cx| m.step(by, w, cx)))
        };
        let warn = !self.beside() && !self.troubles().is_empty();
        // Like the icons beside it: a frame is for what is done once.
        let help = button("help", words::HELP).debug_selector(|| "help".into()).min_w(s(24.0)).px(s(2.0)).justify_center().border_color(rgba(0))
            .map(|b| if self.help { b.bg(rgb(t.selected)) } else { b.bg(rgba(0)).text_color(rgb(t.dim)) })
            .hint(keyed(words::HELP_TIP, "F1"), cx).on_click(cx.listener(|m, _, _, cx| m.toggle_help(cx)));
        let rest = row().gap(s(4.0))
            .children(place.map(|p| div().debug_selector(|| "place".into()).flex_none().flex().justify_end().min_w(s(digits as f32 * 15.0 + 16.0)).pr(s(4.0)).text_size(s(t.size_small)).quiet(t.dim).child(p)))
            .child(arrow("before", "back", words::BEFORE, "←", -1, cx))
            .child(arrow("after", "forward", words::AFTER, "→", 1, cx))
            .child(help)
            .child(icon_button("panel", "panel", "", self.beside()).hint(words::PANEL, cx).debug_selector(|| "panel".into()).relative().children(warn.then(|| dot().absolute().top(s(1.0)).right(s(1.0))))
                .on_click(cx.listener(|m, _, _, cx| m.arrange(!m.beside(), cx))));
        // Longer words wrap also where one row is meant to be enough.
        div().flex_none().min_h(s(36.0)).flex().flex_wrap().items_center().gap_x(s(if slim { 10.0 } else { 14.0 })).gap_y(s(4.0)).px(s(8.0)).py(s(4.0)).bg(t.sheer(t.side, 0.0)).border_b_1().border_color(rgb(t.edge))
            .child(row().when(two, |d| d.w_full()).child(joined(looks)))
            .child(row().gap(s(if slim { 10.0 } else { 14.0 })).map(|d| if two { d.w_full().justify_between() } else { d.ml_auto() }).child(over).child(rest))
    }

    fn message(&self, cx: &mut Context<Self>) -> Option<Div> {
        let t = th();
        let (main, why, act) = match &self.load {
            Load::Done => return None,
            Load::Waiting => (words::LOADING, None, None),
            Load::Failed(w) => (words::CANNOT_SHOW, Some(w.clone()), Some(button("again", words::AGAIN).on_click(cx.listener(|m, _, w, cx| m.show(m.item.clone(), false, w, cx))))),
            Load::Online => (words::ONLINE_FILE, None, Some(button("fetch", words::FETCH).on_click(cx.listener(|m, _, w, cx| m.fetch(w, cx))))),
        };
        Some(div().absolute().size_full().flex().flex_col().items_center().justify_center().gap(s(8.0)).px(s(24.0)).text_center()
            .child(div().text_color(rgb(t.text)).child(main))
            .children(why.map(|w| div().text_size(s(t.size_small)).quiet(t.dim).child(w)))
            .children(act))
    }
}

impl Render for ModelWindow {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        // The theme may have changed.
        self.tell_stage();
        let t = th();
        let (child, placed) = (self.child, self.placed.clone());
        let place = canvas(
            move |b, window, _| {
                let s = window.scale_factor();
                let [l, top, r, bottom] = [b.left(), b.top(), b.right(), b.bottom()].map(|v| (f32::from(v) * s).round() as i32);
                let at = [l, top, r - l, bottom - top];
                if child != 0 && placed.get() != at {
                    placed.set(at);
                    let flags = SWP_NOZORDER | SWP_NOACTIVATE | SWP_ASYNCWINDOWPOS;
                    let _ = unsafe { SetWindowPos(HWND(child as *mut _), None, at[0], at[1], at[2], at[3], flags) };
                }
            },
            |_, _, _, _| {},
        );
        let view = div().flex_1().min_w_0().h_full().relative().bg(rgb(t.quick)).children(self.message(cx)).child(place.absolute().size_full());
        div().size_full().flex().flex_col().bg(rgb(t.window)).text_color(rgb(t.text)).text_size(s(t.size)).line_height(relative(1.4)).font(t.font.clone())
            .track_focus(&self.focus)
            .capture_any_mouse_down(cx.listener(|m, _, window, cx| {
                m.menu_shut = None;
                if m.asked.elapsed() < QUIET {
                    window.prevent_default();
                    cx.stop_propagation();
                }
            }))
            .on_key_down(cx.listener(|m, e, w, cx| m.key(e, w, cx)))
            .child(self.title(window))
            .child(self.tools(window, cx))
            .child(div().flex_1().min_h_0().flex().child(view).children(self.column(window, cx)))
            .children(self.play_bar(window, cx))
    }
}

#[cfg(test)]
impl ModelWindow {
    pub fn loaded(&mut self, info: Info) {
        self.event(ViewerEvent::Loaded { seq: self.seq, info });
    }

    pub fn hears(&mut self, e: impl FnOnce(u64) -> ViewerEvent, cx: &mut Context<Self>) {
        self.hear(e(self.seq), cx);
    }

    /// The files that the viewer was told to read.
    pub fn files(&self) -> Vec<Option<PathBuf>> {
        if self.stage.paint == Paint::Materials { self.sought.files() } else { vec![] }
    }

    /// The click that opened it is long over.
    pub fn awake(&mut self) {
        self.asked -= QUIET;
    }

    /// What is said about pictures.
    pub fn lacks(&self) -> Vec<(&'static str, Vec<String>)> {
        self.lacking()
    }

    pub fn failed(&mut self, error: &str) {
        self.event(ViewerEvent::Failed { seq: self.seq, error: error.into(), busy: false, info: None });
    }

    /// What is said instead of the picture, and beside it.
    pub fn says(&self) -> (Option<String>, Option<String>) {
        let m = match &self.load {
            Load::Done => None,
            Load::Failed(w) => Some(w.clone()),
            l => Some(format!("{l:?}")),
        };
        (m, if self.again { Some("again".into()) } else { self.note.clone() })
    }
}
