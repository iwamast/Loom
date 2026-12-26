//! The window of a model: a frame of our own around what the `clio-viewer` process draws. Each window has a process of
//! its own, which ends with it. Nothing can be drawn on top of the picture, so everything else sits around it.
use super::frame::{button, icon_button, text, window_button};
use super::quick::dimensions;
use super::*;
use clio_viewer::{Client, Cmd, Event as ViewerEvent, Info, Look, Stage, View};
use windows::Win32::Foundation::HWND;
use windows::Win32::UI::WindowsAndMessaging::*;

/// At most so many at a time; one more model takes the place of the one in the newest window.
const WINDOWS: usize = 1;
/// Clicks that belong to the double click that opened the window do nothing in it.
const QUIET: Duration = Duration::from_millis(500);
/// The model before stays up this long before a message takes its place.
const PATIENCE: Duration = Duration::from_millis(150);
const SIZE: (f32, f32) = (1200.0, 800.0);
const HELP_W: f32 = 272.0;

/// What a window is told about a file.
#[derive(Clone, Debug, PartialEq)]
pub(super) struct Item {
    pub rel: String,
    pub path: PathBuf,
    pub key: u64,
    pub online: bool,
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
    main: WeakEntity<Main>,
    /// Of the main window.
    home: AnyWindowHandle,
    focus: FocusHandle,
    hwnd: isize,
    pub item: Item,
    /// The models that were in the list it was opened from.
    pub list: Vec<String>,
    load: Load,
    info: Option<Info>,
    /// The same file is read once more; what is seen of it stays.
    again: bool,
    /// Said until the next model.
    note: Option<String>,
    pub stage: Stage,
    sent: Option<Stage>,
    help: bool,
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
        Some(Item { rel: e.rel.clone(), path: o.project.abs(&e.rel), key: e.key, online: e.online })
    }

    /// Shows a model in a window of its own.
    pub(super) fn open_model(&mut self, rel: &str, cx: &mut Context<Self>) {
        let Some(item) = self.model_item(rel) else { return };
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
        let options = WindowOptions {
            window_bounds: Some(crate::place(self.layout.model, SIZE, cx)),
            window_min_size: Some(size(px(720.0), px(420.0))),
            titlebar: Some(TitlebarOptions { title: Some("Cliotheca".into()), appears_transparent: true, ..Default::default() }),
            ..Default::default()
        };
        let opening = cx.open_window(options, move |window, cx| cx.new(|cx| ModelWindow::new(main, home, item, list, window, cx)));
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
            let Ok(rel) = h.read_with(cx, |w, _| w.item.rel.clone()) else { continue };
            let now = self.model_item(&rel);
            let _ = h.update(cx, |w, window, cx| w.follow(now, window, cx));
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
        if self.quick.is_open() || self.setup_front() || !self.dialogs.is_empty() || self.context.is_some() || self.files.renaming.is_some() || self.typing(window, cx) {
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
    fn new(main: WeakEntity<Main>, home: AnyWindowHandle, item: Item, list: Vec<String>, window: &mut Window, cx: &mut Context<Self>) -> Self {
        let hwnd = match HasWindowHandle::window_handle(window).map(|h| h.as_raw()) {
            Ok(RawWindowHandle::Win32(h)) => h.hwnd.get(),
            _ => 0,
        };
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
        let mut w = Self {
            main, home, focus, hwnd, item: item.clone(), list, load: Load::Waiting, info: None, again: false, note: None, stage: Stage::default(), sent: None, help: false,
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

    fn send(&mut self, c: &Cmd) {
        if let Some(Err(e)) = self.viewer.as_mut().map(|v| v.send(c)) {
            log(|| format!("model viewer: {e:#}")); // an Exited event follows
        }
    }

    fn start(&mut self, cx: &mut Context<Self>) -> anyhow::Result<()> {
        // Tests see what would be shown, not a real window.
        if self.viewer.is_some() || cfg!(test) {
            return Ok(());
        }
        let exe = std::env::current_exe()?.with_file_name("clio-viewer.exe");
        let (tx, mut rx) = unbounded();
        let v = Client::spawn(&exe, self.hwnd, move |e| drop(tx.unbounded_send(e)))?;
        log(|| format!("model viewer started pid={}", v.id()));
        self.viewer = Some(v);
        self.sent = None;
        self.tell_stage();
        self._events = Some(cx.spawn(async move |this, cx| {
            while let Some(e) = rx.next().await {
                let r = this.update(cx, |m, cx| {
                    m.event(e);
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
        window.set_window_title(&format!("{name} - Cliotheca"));
        self.since = std::time::Instant::now();
        self.again = keep && self.load == Load::Done;
        self.note = None;
        let online = item.online;
        self.item = item;
        if !self.again {
            (self.load, self.info) = (Load::Waiting, None);
        }
        if online {
            self.load = Load::Online;
            self.visible(false);
            self.send(&Cmd::Close);
        } else if let Err(e) = self.start(cx) {
            self.load = Load::Failed(format!("表示用プロセスを起動できません: {e:#}"));
        } else {
            self.send(&Cmd::Open { seq, path, keep });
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

    fn event(&mut self, e: ViewerEvent) {
        match e {
            ViewerEvent::Ready { hwnd } => {
                self.child = hwnd;
                self.placed.set([0; 4]);
            }
            ViewerEvent::Loaded { seq, info } if seq == self.seq => {
                log(|| format!("model {} in {} ms", self.item.rel, self.since.elapsed().as_millis()));
                (self.load, self.info, self.again) = (Load::Done, Some(info), false);
                self.visible(true);
            }
            ViewerEvent::Failed { seq, error, busy } if seq == self.seq => {
                log(|| format!("model {} failed: {error}", self.item.rel));
                // When the other program finishes writing, the change itself opens the file again.
                let why = if busy { "ほかのアプリが書き込み中です".to_string() } else { error };
                if std::mem::take(&mut self.again) {
                    self.note = Some(format!("読み直せません: {why}"));
                } else {
                    self.load = Load::Failed(why);
                    self.visible(false);
                }
            }
            ViewerEvent::Speed(v) => self.note = Some(format!("飛ぶ速さ {} m/秒", if v < 10.0 { format!("{v:.1}") } else { format!("{v:.0}") })),
            ViewerEvent::Exited => {
                log(|| "model viewer exited".into());
                (self.viewer, self.child, self.sent, self.again) = (None, 0, None, false);
                self.load = Load::Failed("表示用プロセスが終了しました".into());
            }
            _ => {}
        }
    }

    pub(super) fn follow(&mut self, now: Option<Item>, window: &mut Window, cx: &mut Context<Self>) {
        match now {
            Some(i) if i.key != self.item.key => self.show(i, true, window, cx),
            Some(i) if i.online != self.item.online && self.load == Load::Online => self.show(i, false, window, cx),
            Some(_) => {}
            None => {
                self.note = Some("このファイルは、元の場所に見つかりません".into());
                cx.notify();
            }
        }
    }

    fn change(&mut self, f: impl FnOnce(&mut Stage), cx: &mut Context<Self>) {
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
        let k = &e.keystroke;
        if k.modifiers.control || k.modifiers.alt || k.modifiers.platform {
            return;
        }
        match k.key.as_str() {
            "left" => self.step(-1, window, cx),
            "right" => self.step(1, window, cx),
            _ if e.is_held => {}
            "escape" if self.help => self.toggle_help(cx),
            "escape" => window.remove_window(),
            "f1" => self.toggle_help(cx),
            "f" => self.send(&Cmd::Fit),
            "1" => self.change(|s| s.look = Look::Lit, cx),
            "2" => self.change(|s| s.look = Look::Wire, cx),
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
            .child(div().flex_none().pl(s(12.0)).pr(s(8.0)).child(icon("logo", 16.0, t.logo)))
            .child(text(name).flex_1().min_w_0().font_weight(FontWeight::SEMIBOLD).text_color(rgb(t.strong)))
            .child(window_button("minimize", WindowControlArea::Min, t.hover))
            .child(window_button(if window.is_maximized() { "restore" } else { "maximize" }, WindowControlArea::Max, t.hover))
            .child(window_button("close", WindowControlArea::Close, t.close))
    }

    fn tools(&self, cx: &mut Context<Self>) -> Div {
        let (t, st) = (th(), &self.stage);
        let on = |b: Stateful<Div>, active: bool| b.when(active, |b| b.bg(rgb(t.selected)).border_color(rgb(t.accent)));
        // These say nothing about UVs laid out flat.
        let solid = st.look != Look::Uv;
        let row = || div().flex_none().flex().items_center().gap(s(4.0));
        let mut looks = row();
        for (n, (look, label)) in [(Look::Lit, "Lit"), (Look::Wire, "Wire"), (Look::Uv, "UV")].into_iter().enumerate() {
            looks = looks.child(on(button(("look", n), label), st.look == look).on_click(cx.listener(move |m, _, _, cx| m.change(|s| s.look = look, cx))));
        }
        let mut views = row();
        for (n, (view, label)) in [(View::Persp, "パース"), (View::Top, "上"), (View::Front, "前"), (View::Side, "横")].into_iter().enumerate() {
            views = views.child(on(button(("view", n), label), st.view == view).on_click(cx.listener(move |m, _, _, cx| m.change(|s| s.view = view, cx))));
        }
        let shown = row()
            .child(on(button("grid", "グリッド"), st.grid).on_click(cx.listener(|m, _, _, cx| m.change(|s| s.grid = !s.grid, cx))))
            .child(on(button("numbers", "数値"), st.numbers && st.grid).when(!st.grid, |b| b.opacity(0.4)).on_click(cx.listener(|m, _, _, cx| m.change(|s| s.numbers = !s.numbers, cx))))
            .child(on(button("person", "人型"), st.person).on_click(cx.listener(|m, _, _, cx| m.change(|s| s.person = !s.person, cx))));
        let at = self.list.iter().position(|r| *r == self.item.rel);
        let place = at.filter(|_| self.list.len() > 1).map(|i| format!("{} / {}", i + 1, self.list.len()));
        let arrow = |id, name, by: isize, cx: &mut Context<Self>| {
            let more = at.and_then(|i| i.checked_add_signed(by)).is_some_and(|i| i < self.list.len());
            icon_button(id, name, "", false).when(!more, |b| b.opacity(0.35)).on_click(cx.listener(move |m, _, w, cx| m.step(by, w, cx)))
        };
        // A second row where one is too narrow for it all.
        div().flex_none().min_h(s(36.0)).flex().flex_wrap().items_center().gap_x(s(14.0)).gap_y(s(4.0)).px(s(8.0)).py(s(4.0)).bg(t.sheer(t.side, 0.0)).border_b_1().border_color(rgb(t.edge))
            .child(looks)
            .child(views.when(!solid, |d| d.opacity(0.4)))
            .child(shown.when(!solid, |d| d.opacity(0.4)))
            .child(button("focus", "フォーカス（F）").on_click(cx.listener(|m, _, _, _| m.send(&Cmd::Fit))))
            .child(row().ml_auto()
            .children(place.map(|p| div().flex_none().pr(s(4.0)).text_size(s(t.size_small)).quiet(t.dim).child(p)))
            .child(arrow("before", "back", -1, cx))
            .child(arrow("after", "forward", 1, cx))
            .child(on(button("help", "？"), self.help).on_click(cx.listener(|m, _, _, cx| m.toggle_help(cx)))))
    }

    fn facts(&self) -> Div {
        let t = th();
        let mut v: Vec<(&str, String)> = vec![];
        if let Some(i) = &self.info {
            let size = i.size.map_or(String::new(), |s| dimensions(s, true));
            v = vec![
                ("寸法", if i.meters { size } else { format!("{size}（単位不明: 1 = 1 m として表示）") }),
                ("ポリゴン（三角形）", listing::thousands(i.triangles)), ("頂点", listing::thousands(i.vertices)),
                ("マテリアル", i.materials.to_string()), ("UV セット", i.uv_sets.to_string()), ("パーツ", i.parts.to_string()),
            ];
        }
        let note = if self.again { Some("読み直しています…".to_string()) } else if self.stage.look == Look::Uv && self.info.as_ref().is_some_and(|i| i.uv_sets == 0) { Some("このモデルには UV がありません".into()) } else { self.note.clone() };
        let part = |(k, v): (&'static str, String)| div().flex_none().flex().gap(s(6.0)).child(div().quiet(t.faint).child(k)).child(div().text_color(rgb(t.item)).child(v));
        // A second row where one is too narrow for it all.
        div().flex_none().min_h(s(26.0)).flex().flex_wrap().items_center().gap_x(s(16.0)).gap_y(s(1.0)).px(s(12.0)).py(s(4.0)).bg(t.sheer(t.window, 0.0)).border_t_1().border_color(rgb(t.edge)).text_size(s(t.size_small))
            .children(v.into_iter().map(part))
            .children(note.map(|n| div().flex_none().text_color(rgb(t.warn)).child(n)))
    }

    fn help_panel(&self) -> Div {
        let t = th();
        let part = |title: &'static str, rows: &[(&'static str, &'static str)]| {
            div().flex().flex_col().gap(s(4.0))
                .child(div().font_weight(FontWeight::SEMIBOLD).text_color(rgb(t.heading)).child(title))
                .children(rows.iter().map(|(k, v)| div().flex().gap(s(8.0)).child(div().w(s(108.0)).flex_none().text_color(rgb(t.item)).child(*k)).child(div().flex_1().min_w_0().quiet(t.dim).child(*v))))
        };
        div().w(s(HELP_W)).flex_none().h_full().border_l_1().border_color(rgb(t.edge)).bg(t.sheer(t.side, 0.0)).child(
            div().id("model-help").size_full().overflow_y_scroll().flex().flex_col().gap(s(12.0)).p(s(12.0)).text_size(s(t.size_small))
                .child(part("視点", &[("左ドラッグ", "回転"), ("Alt＋左ドラッグ", "パン"), ("中ドラッグ", "パン"), ("ホイール", "カーソルの方へズーム"), ("Alt＋右ドラッグ", "ズーム"), ("F", "モデルにフォーカス")]))
                .child(part("飛んで見る", &[("右ドラッグ", "見回す"), ("右を押しながら\nW A S D", "前・左・後ろ・右へ"), ("Q E", "下・上へ"), ("ホイール", "速さを変える")]))
                .child(part("表示", &[("1  2  3", "Lit・Wire・UV"), ("4  5  6  7", "パース・上・前・横"), ("G", "グリッド"), ("N", "グリッドの数値"), ("H", "人型（180 cm）")]))
                .child(part("ファイル", &[("← →", "前後のモデル"), ("Esc", "閉じる")]))
                .child(div().quiet(t.faint).child("上・前・横では回転できないので、左と右のドラッグもパンになります。数値の単位は m です。")),
        )
    }

    fn message(&self, cx: &mut Context<Self>) -> Option<Div> {
        let t = th();
        let (main, why, act) = match &self.load {
            Load::Done => return None,
            Load::Waiting => ("読み込み中…", None, None),
            Load::Failed(w) => ("このモデルを表示できません", Some(w.clone()), Some(button("again", "もう一度開く").on_click(cx.listener(|m, _, w, cx| m.show(m.item.clone(), false, w, cx))))),
            Load::Online => ("オンラインのみのファイルかもしれません。表示するとダウンロードします", None, Some(button("fetch", "ダウンロードして表示").on_click(cx.listener(|m, _, w, cx| m.fetch(w, cx))))),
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
                if m.asked.elapsed() < QUIET {
                    window.prevent_default();
                    cx.stop_propagation();
                }
            }))
            .on_key_down(cx.listener(|m, e, w, cx| m.key(e, w, cx)))
            .child(self.title(window))
            .child(self.tools(cx))
            .child(div().flex_1().min_h_0().flex().child(view).children(self.help.then(|| self.help_panel())))
            .child(self.facts())
    }
}

#[cfg(test)]
impl ModelWindow {
    pub fn loaded(&mut self, info: Info) {
        self.event(ViewerEvent::Loaded { seq: self.seq, info });
    }

    pub fn failed(&mut self, error: &str) {
        self.event(ViewerEvent::Failed { seq: self.seq, error: error.into(), busy: false });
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
