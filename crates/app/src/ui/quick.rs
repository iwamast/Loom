//! Quick look: a large view of the selected file, drawn by the `loom-viewer` process into a
//! child window. GPUI cannot draw on top of that window, so all controls sit around it.
use super::details::kind_name;
use super::frame::{button, icon_button, text};
use super::light::unread;
use super::panel::{check, joined, paints, segment};
use super::skins::{Sought, chart, depth, name_text, path_text, seek, tone_facts, tone_range};
use super::*;
use super::reader::Reader;
use loom_media::text::{self, Text};
use loom_viewer::{Client, Cmd, Event as ViewerEvent, Info, Look, Opts, Paint, Stage, Take};
use std::sync::Arc;
use windows::Win32::Foundation::HWND;
use windows::Win32::UI::WindowsAndMessaging::*;

/// The process stays warm for a while, since starting the GPU takes about half a second.
const IDLE: Duration = Duration::from_secs(60);
/// The previous picture stays up this long before the stand-in thumbnail replaces it.
const PATIENCE: Duration = Duration::from_millis(120);
/// Column of facts on the right.
const FACTS_W: f32 = 250.0;
const TOOLS_H: f32 = 40.0;
const NO_PREVIEW: &str = "プレビューできません";

enum Load {
    Waiting,
    Done(Info),
    /// Why, or nothing when files of that type cannot be looked at.
    Failed(String),
    Text(Arc<Text>),
    /// Looking at it would download it: that is for the user to say.
    Online,
}

struct Item {
    rel: String,
    /// What it is in the list: the set that it belongs to, or the file itself.
    from: String,
    key: u64,
    /// Request number; replies to older ones are ignored.
    seq: u64,
    load: Load,
    /// Known although it cannot be shown.
    facts: Option<Info>,
    /// It has only just been asked for.
    soon: bool,
}

/// A picture that moves. The viewer keeps the time.
#[derive(Clone, Copy, Default)]
struct Running {
    /// Counts the wishes: what is said about an older one is not heard.
    turn: u64,
    on: bool,
    frame: i32,
}

#[derive(Default)]
pub struct QuickLook {
    item: Option<Item>,
    /// How pictures are shown, and how models are.
    opts: Opts,
    pub stage: Stage,
    sought: Sought,
    zoom: f32,
    film: Running,
    /// Which page of an Illustrator file, from 0.
    page: u32,
    pub(super) reader: Reader,
    viewer: Option<Client>,
    _events: Option<Task<()>>,
    hwnd: isize,
    /// Where the child window was last put, in physical pixels.
    placed: Rc<Cell<[i32; 4]>>,
    seq: u64,
    generation: u64,
    opened_at: Option<std::time::Instant>,
}

impl QuickLook {
    pub fn is_open(&self) -> bool {
        self.item.is_some()
    }

    /// What it is in the list, and which file of that is seen.
    #[cfg(test)]
    pub fn shown(&self) -> Option<(&str, &str)> {
        self.item.as_ref().map(|i| (i.from.as_str(), i.rel.as_str()))
    }

    #[cfg(test)]
    pub fn page(&self) -> u32 {
        self.page
    }

    #[cfg(test)]
    pub fn running(&self) -> (bool, i32) {
        (self.film.on, self.film.frame)
    }

    /// What is read, if it is a text.
    pub(super) fn text(&self) -> Option<&Arc<Text>> {
        match &self.item.as_ref()?.load {
            Load::Text(x) => Some(x),
            _ => None,
        }
    }

    fn show(&self, on: bool) {
        if self.hwnd != 0 {
            // Asynchronous: never wait for the other process.
            let _ = unsafe { ShowWindowAsync(HWND(self.hwnd as *mut _), if on { SW_SHOWNA } else { SW_HIDE }) };
        }
    }

    /// Ends the other process at once.
    pub fn stop(&mut self) {
        self.generation += 1;
        (self._events, self.viewer, self.hwnd) = (None, None, 0);
    }

    fn send(&mut self, c: &Cmd) {
        if let Some(v) = &mut self.viewer {
            if let Err(e) = v.send(c) {
                log(|| format!("viewer: {e:#}")); // an Exited event follows
            }
        }
    }
}

impl Main {
    /// As if the viewer had said it.
    #[cfg(test)]
    pub(super) fn quick_hears(&mut self, e: &dyn Fn(u64) -> ViewerEvent, cx: &mut Context<Self>) {
        if let Some(seq) = self.quick.item.as_ref().map(|i| i.seq) {
            self.viewer_event(e(seq));
            cx.notify();
        }
    }

    fn start_viewer(&mut self, cx: &mut Context<Self>) -> anyhow::Result<()> {
        if self.quick.viewer.is_some() {
            return Ok(());
        }
        let exe = std::env::current_exe()?.with_file_name("loom-viewer.exe");
        let (tx, mut rx) = unbounded();
        let v = Client::spawn(&exe, self.hwnd, move |e| drop(tx.unbounded_send(e)))?;
        log(|| format!("viewer started pid={}", v.id()));
        self.quick.viewer = Some(v);
        self.quick.film = Running::default();
        let opts = self.quick.opts;
        self.quick.send(&Cmd::Opts(opts));
        self.quick._events = Some(cx.spawn(async move |this, cx| {
            while let Some(e) = rx.next().await {
                let r = this.update(cx, |m, cx| {
                    let new = matches!(e, ViewerEvent::Loaded { .. });
                    m.viewer_event(e);
                    if new {
                        m.find_quick(cx);
                    }
                    cx.notify();
                });
                if r.is_err() {
                    break;
                }
            }
        }));
        Ok(())
    }

    fn viewer_event(&mut self, e: ViewerEvent) {
        let q = &mut self.quick;
        match e {
            ViewerEvent::Ready { hwnd } => {
                q.hwnd = hwnd;
                q.placed.set([0; 4]);
            }
            ViewerEvent::Loaded { seq, info } => {
                if let Some(i) = q.item.as_mut().filter(|i| i.seq == seq) {
                    let t = q.opened_at.take().map_or(0, |t| t.elapsed().as_millis());
                    log(|| format!("quick look {} in {t} ms{}", i.rel, info.why.as_ref().map_or(String::new(), |w| format!(", only its small picture: {w}"))));
                    q.page = info.at;
                    (q.film.on, q.film.frame) = (info.width > 0 && !info.takes.is_empty(), 1);
                    i.load = Load::Done(info);
                    q.show(true);
                }
            }
            ViewerEvent::Failed { seq, error, busy, info } => {
                if let Some(i) = q.item.as_mut().filter(|i| i.seq == seq) {
                    log(|| format!("quick look {} failed: {error}", i.rel));
                    // When the other program finishes writing, the change itself opens the file again.
                    i.facts = info;
                    i.load = Load::Failed(if busy { "ほかのアプリが書き込み中です".into() } else { error });
                    q.show(false);
                }
            }
            ViewerEvent::Zoom(z) => q.zoom = z,
            ViewerEvent::Texture { seq, n, error } => if q.item.as_ref().is_some_and(|i| i.seq == seq) {
                if let Some(s) = q.sought.told(n) {
                    (s.done, s.error) = (true, error.map(|e| unread(&e)));
                }
            },
            ViewerEvent::Frame { seq, turn, frame, on, .. } => if turn == q.film.turn && q.item.as_ref().is_some_and(|i| i.seq == seq) {
                (q.film.on, q.film.frame) = (on, frame);
            },
            // Only in a window for models.
            ViewerEvent::Speed(_) | ViewerEvent::Tones { .. } | ViewerEvent::Flaws { .. } | ViewerEvent::Turned(_) | ViewerEvent::Panorama { .. } | ViewerEvent::NoPanorama { .. } => {}
            ViewerEvent::Exited => {
                log(|| "viewer exited".into());
                (q.viewer, q.hwnd) = (None, 0);
                if let Some(i) = &mut q.item {
                    i.load = Load::Failed("表示用プロセスが終了しました。もう一度開いてください".into());
                }
            }
        }
    }

    /// Shows the current item. `keep` leaves the camera as it is.
    pub(super) fn open_quick(&mut self, keep: bool, cx: &mut Context<Self>) {
        let v = self.tabs.cur();
        // The one that was picked last may be gone while others are still selected.
        let file = v.anchor.iter().chain(&v.selected).filter_map(|r| self.entry(r)).find(|e| e.kind != Kind::Dir).cloned();
        let Some(e) = file else {
            log(|| format!("nothing to look at: {:?} of {}", self.tabs.cur().anchor, self.tabs.cur().selected.len()));
            self.note = Some("クイックルックで見るファイルを選んでください".into());
            return cx.notify();
        };
        self.tabs.cur_mut().anchor = Some(e.rel.clone());
        self.look_at(&e.rel, keep, cx);
    }

    /// Also at what is not in the list, as from the shelf. A set begins with the picture in front.
    pub(super) fn look_at(&mut self, rel: &str, keep: bool, cx: &mut Context<Self>) {
        let front = self.front_of(rel).map_or(rel, |e| &e.rel).to_string();
        self.look_from(rel, &front, keep, cx);
    }

    pub(super) fn look_from(&mut self, from: &str, rel: &str, keep: bool, cx: &mut Context<Self>) {
        let Some(e) = self.entry(rel).cloned() else { return };
        let Some(path) = self.open.as_ref().map(|o| o.project.abs(&e.rel)) else { return };
        self.menu = Menu::None;
        self.quick.seq += 1;
        self.quick.generation += 1;
        let seq = self.quick.seq;
        self.quick.opened_at = Some(std::time::Instant::now());
        if !keep {
            self.quick.page = 0;
            self.quick.sought = Sought::default();
        }
        let mut load = Load::Waiting;
        if !e.is_picture() && e.kind != Kind::Mesh {
            self.quick.show(false);
            self.quick.send(&Cmd::Close);
            load = if !e.online {
                self.read_text(seq, path, cx);
                // What was read before stays until the new one is there.
                match self.quick.text().filter(|_| keep) {
                    Some(x) => Load::Text(x.clone()),
                    None => Load::Waiting,
                }
            } else if text::is_known(&path) { Load::Online } else { Load::Failed(String::new()) };
        } else if e.online {
            load = Load::Online;
            self.quick.show(false);
            self.quick.send(&Cmd::Close);
        } else if let Err(e) = self.start_viewer(cx) {
            load = Load::Failed(format!("表示用プロセスを起動できません: {e:#}"));
        } else {
            if e.kind == Kind::Mesh {
                // The window of a model may have changed it.
                self.quick.stage.paint = self.paint_of_models();
                self.tell_quick();
            }
            self.quick.send(&Cmd::Open { seq, path, keep, page: self.quick.page });
            cx.spawn(async move |this, cx| {
                cx.background_executor().timer(PATIENCE).await;
                let _ = this.update(cx, |m, _| {
                    if m.quick.item.as_ref().is_some_and(|i| i.seq == seq && matches!(i.load, Load::Waiting) && i.facts.is_none()) {
                        m.quick.show(false);
                    }
                });
            })
            .detach();
        }
        if !matches!(load, Load::Text(_)) {
            self.quick.reader = Reader::default();
        }
        self.quick.item = Some(Item { soon: !e.is_picture() && e.kind != Kind::Mesh, rel: e.rel, from: from.to_string(), key: e.key, seq, load, facts: None });
        cx.notify();
    }

    /// Any other file may be made of text.
    fn read_text(&mut self, seq: u64, path: PathBuf, cx: &mut Context<Self>) {
        let job = cx.background_executor().spawn(async move { text::read(&path) });
        cx.spawn(async move |this, cx| {
            cx.background_executor().timer(PATIENCE).await;
            let _ = this.update(cx, |m, cx| if let Some(i) = m.quick.item.as_mut().filter(|i| i.seq == seq) {
                i.soon = false;
                cx.notify();
            });
        })
        .detach();
        cx.spawn(async move |this, cx| {
            let found = job.await;
            let _ = this.update(cx, |m, cx| {
                let Some(i) = m.quick.item.as_mut().filter(|i| i.seq == seq) else { return };
                let same = |x: &Text| matches!(&i.load, Load::Text(old) if old.all == x.all);
                i.load = match found {
                    Ok(Some(x)) => {
                        // What was selected may be anywhere now.
                        if !same(&x) {
                            m.quick.reader.forget();
                        }
                        Load::Text(Arc::new(x))
                    }
                    Ok(None) => Load::Failed(String::new()),
                    Err(e) => Load::Failed(unread(&format!("{e:#}"))),
                };
                let t = m.quick.opened_at.take().map_or(0, |t| t.elapsed().as_millis());
                log(|| format!("quick look {} read in {t} ms", i.rel));
                cx.notify();
            });
        })
        .detach();
    }

    pub(super) fn close_quick(&mut self, cx: &mut Context<Self>) {
        if self.quick.item.take().is_none() {
            return;
        }
        self.quick.show(false);
        self.quick.send(&Cmd::Close);
        self.quick.generation += 1;
        let g = self.quick.generation;
        cx.spawn(async move |this, cx| {
            cx.background_executor().timer(IDLE).await;
            let _ = this.update(cx, |m, _| {
                if m.quick.generation == g {
                    log(|| "viewer stopped (idle)".into());
                    // Dropping the task first: this exit is not a failure.
                    (m.quick._events, m.quick.viewer, m.quick.hwnd) = (None, None, 0);
                }
            });
        })
        .detach();
        cx.notify();
    }

    /// Follows changes on disk: reloads the file when it was saved, closes when it is gone.
    pub(super) fn sync_quick(&mut self, cx: &mut Context<Self>) {
        let Some(i) = &self.quick.item else { return };
        match self.entry(&i.rel) {
            None => self.close_quick(cx),
            Some(e) if e.key != i.key => {
                let (rel, from) = (i.rel.clone(), i.from.clone());
                self.look_from(&from, &rel, true, cx);
            }
            _ => {}
        }
    }

    fn set_opts(&mut self, f: impl FnOnce(&mut Opts), cx: &mut Context<Self>) {
        f(&mut self.quick.opts);
        self.quick.opts.ev = self.quick.opts.ev.clamp(-10.0, 10.0);
        let o = self.quick.opts;
        self.quick.send(&Cmd::Opts(o));
        cx.notify();
    }

    /// How many frames the picture has that is seen, if it moves.
    fn film(&self) -> Option<i32> {
        match &self.quick.item.as_ref()?.load {
            Load::Done(i) if i.width > 0 => i.takes.first().map(|t| t.end),
            _ => None,
        }
    }

    fn run_film(&mut self, on: bool, from: Option<i32>, cx: &mut Context<Self>) {
        let f = &mut self.quick.film;
        f.turn += 1;
        (f.on, f.frame) = (on, from.unwrap_or(f.frame));
        let c = Cmd::Play { turn: f.turn, on, take: 0, from };
        self.quick.send(&c);
        cx.notify();
    }

    fn play_film(&mut self, cx: &mut Context<Self>) {
        if self.film().is_some() {
            self.run_film(!self.quick.film.on, None, cx);
        }
    }

    /// To the next frame or the one before, and no further. After the last one comes the first.
    fn film_by(&mut self, by: i32, cx: &mut Context<Self>) {
        if let Some(n) = self.film() {
            self.run_film(false, Some((self.quick.film.frame - 1 + by).rem_euclid(n) + 1), cx);
        }
    }

    /// How many artboards there are to go through, also while the next one comes.
    fn pages(&self) -> Option<u32> {
        let i = self.quick.item.as_ref()?;
        let info = match &i.load {
            Load::Done(info) => info,
            Load::Waiting => i.facts.as_ref()?,
            _ => return None,
        };
        Some(info.pages).filter(|n| *n > 1)
    }

    /// The one that is seen stays until the next one is drawn.
    fn page_by(&mut self, by: i32, cx: &mut Context<Self>) {
        let (Some(n), Some(i)) = (self.pages(), self.quick.item.as_mut()) else { return };
        let info = match &mut i.load {
            Load::Done(info) => Some(std::mem::take(info)),
            _ => i.facts.take(),
        };
        let (rel, from) = (i.rel.clone(), i.from.clone());
        self.quick.page = (self.quick.page as i32 + by).rem_euclid(n as i32) as u32;
        self.look_from(&from, &rel, true, cx);
        if let Some(i) = self.quick.item.as_mut() {
            i.facts = info;
        }
    }

    /// Of a model there is nothing to see here but the model.
    fn tell_quick(&mut self) {
        let t = th();
        let st = &mut self.quick.stage;
        (st.quick, st.grid, st.numbers, st.person) = (true, false, false, false);
        (st.ground, st.ink, st.font) = (t.quick, t.quick, t.font.family.to_string());
        let st = st.clone();
        self.quick.send(&Cmd::Stage(st));
    }

    fn set_stage(&mut self, f: impl FnOnce(&mut Stage), cx: &mut Context<Self>) {
        let before = self.quick.stage.paint;
        f(&mut self.quick.stage);
        self.tell_quick();
        let now = self.quick.stage.paint;
        self.keep_paint(now);
        if now != before && now == Paint::Materials {
            self.find_quick(cx);
        }
        cx.notify();
    }

    /// Looks for the pictures of the model that is seen, and has them read if they are to be seen.
    pub(super) fn find_quick(&mut self, cx: &mut Context<Self>) {
        let Some((rel, seq, info)) = self.quick.item.as_ref().and_then(|i| if let Load::Done(x) = &i.load { Some((i.rel.clone(), i.seq, x.clone())) } else { None }) else { return };
        let Some(root) = self.open.as_ref().map(|o| o.project.root.clone()).filter(|_| !info.slots.is_empty()) else { return };
        let kept = info.clone();
        let (near, path) = (self.near(&rel, &info), self.open.as_ref().unwrap().project.abs(&rel));
        let job = cx.background_executor().spawn(async move { seek(&root, &path, &rel, &info, near) });
        cx.spawn(async move |this, cx| {
            let found = job.await;
            let _ = this.update(cx, |m, cx| if m.quick.item.as_ref().is_some_and(|i| i.seq == seq) {
                m.quick.sought = found;
                m.quick.sought.kits = m.kits(&super::kits::bases(&kept, &m.quick.sought));
                if m.quick.stage.paint == Paint::Materials {
                    let c = m.quick.sought.textures(seq, &Default::default());
                    m.quick.send(&c);
                }
                cx.notify();
            });
        })
        .detach();
    }

    fn quick_step(&mut self, by: isize, window: &Window, cx: &mut Context<Self>) {
        let before = self.tabs.cur().anchor.clone();
        if self.quick.item.as_ref().map(|i| &i.from) != before.as_ref() {
            return; // from elsewhere: it has no neighbours
        }
        // Past the other pictures of the same set.
        let own = before.as_deref().and_then(|b| self.block(b));
        let mut last = before.clone();
        loop {
            self.step(by, true, window, cx);
            let now = self.tabs.cur().anchor.clone();
            if now == last {
                // Nothing else is there.
                let v = self.tabs.cur_mut();
                (v.selected, v.anchor) = (before.iter().cloned().collect(), before.clone());
                return self.step(0, false, window, cx);
            }
            let block = now.as_deref().and_then(|b| self.block(b));
            if own.is_none() || block != own {
                // From below one comes to the set, not to its last picture.
                if let Some(id) = block.filter(|_| by < 0) {
                    let v = self.tabs.cur_mut();
                    (v.selected, v.anchor) = ([id.clone()].into(), Some(id));
                    self.step(0, false, window, cx);
                }
                break;
            }
            last = now;
        }
        self.open_quick(false, cx);
    }

    /// The set that an item of the list is, or belongs to while it is unfolded.
    fn block(&self, id: &str) -> Option<String> {
        let v = self.tabs.cur();
        if v.sets.all.contains_key(id) { Some(id.to_string()) } else { v.sets.inner.get(id).map(|x| x.0.clone()) }
    }

    /// The pictures of the set that is looked at, and which one it is.
    fn quick_parts(&self) -> Option<(Vec<(String, String)>, usize)> {
        let i = self.quick.item.as_ref()?;
        let x = self.set(&self.block(&i.from)?)?;
        let at = x.parts.iter().position(|p| p.rel == i.rel)?;
        Some((x.parts.iter().map(|p| (p.rel.clone(), self.ends.role(p.row))).collect(), at))
    }

    /// Another picture of the same set, seen in the same way.
    fn quick_part(&mut self, n: usize, window: &Window, cx: &mut Context<Self>) {
        let Some((parts, at)) = self.quick_parts() else { return };
        let Some((rel, _)) = parts.get(n).filter(|_| n != at) else { return };
        let Some(from) = self.quick.item.as_ref().map(|i| i.from.clone()) else { return };
        // The list goes along where the pictures are in it.
        let from = if sets::is_set(&from) { from } else {
            let v = self.tabs.cur_mut();
            (v.selected, v.anchor) = ([rel.clone()].into(), Some(rel.clone()));
            self.step(0, false, window, cx);
            rel.clone()
        };
        self.look_from(&from, rel, true, cx);
    }

    pub(super) fn quick_key(&mut self, e: &KeyDownEvent, window: &Window, cx: &mut Context<Self>) {
        if self.text_key(e, cx) {
            return;
        }
        if e.keystroke.modifiers.control {
            if e.keystroke.key == "c" {
                let rel = self.quick.item.as_ref().map(|i| i.rel.clone());
                let rels = if rel == self.tabs.cur().anchor { self.selection() } else { rel.into_iter().collect() };
                self.copy_paths(&rels, cx);
            }
            return;
        }
        let mesh = self.quick.item.as_ref().and_then(|i| self.entry(&i.rel)).is_some_and(|e| e.kind == Kind::Mesh);
        if mesh {
            let paint = |p: Paint| move |s: &mut Stage| (s.look, s.paint) = (Look::Lit, p);
            match e.keystroke.key.as_str() {
                "l" => return self.set_stage(paint(Paint::Clay), cx),
                "t" => return self.set_stage(paint(Paint::Materials), cx),
                "w" => return self.set_stage(|s| s.wire = !s.wire, cx),
                "u" => return self.set_stage(|s| s.look = if s.look == Look::Uv { Look::Lit } else { Look::Uv }, cx),
                "r" | "g" | "b" | "a" | "[" | "]" | "1" => return,
                _ => {}
            }
        }
        let channel = |n: u8| move |o: &mut Opts| o.channel = if o.channel == n { 0 } else { n };
        match e.keystroke.key.as_str() {
            "space" | "escape" if !e.is_held => self.close_quick(cx),
            "enter" if !e.is_held => {
                let rel = self.quick.item.as_ref().map(|i| i.rel.clone());
                if let Some(r) = rel.filter(|r| self.entry(r).is_some_and(|e| e.kind == Kind::Mesh)) {
                    self.open_model(&r, cx);
                }
            }
            k @ ("up" | "down") if self.quick_parts().is_some() => {
                let at = self.quick_parts().map_or(0, |p| p.1);
                if let Some(n) = at.checked_add_signed(if k == "up" { -1 } else { 1 }) {
                    self.quick_part(n, window, cx);
                }
            }
            "left" | "up" => self.quick_step(-1, window, cx),
            "right" | "down" => self.quick_step(1, window, cx),
            "r" => self.set_opts(channel(1), cx),
            "g" => self.set_opts(channel(2), cx),
            "b" => self.set_opts(channel(3), cx),
            "a" => self.set_opts(channel(4), cx),
            "t" => self.set_opts(|o| o.tiles = o.tiles % 3 + 1, cx),
            "[" => self.set_opts(|o| o.ev -= 0.5, cx),
            "]" => self.set_opts(|o| o.ev += 0.5, cx),
            "f" => self.quick.send(&Cmd::Fit),
            "p" if !e.is_held => self.play_film(cx),
            k @ ("," | ".") => {
                let by = if k == "," { -1 } else { 1 };
                if self.pages().is_some() { self.page_by(by, cx) } else { self.film_by(by, cx) }
            }
            "1" => self.quick.send(&Cmd::ActualSize),
            _ => {}
        }
    }

    pub(super) fn quick_panel(&mut self, window: &Window, cx: &mut Context<Self>) -> AnyElement {
        let Some((rel, message, info)) = self.quick.item.as_ref().map(|i| match &i.load {
            Load::Waiting if i.facts.is_some() => (i.rel.clone(), None, i.facts.clone()),
            // Most texts are there before this could be read.
            Load::Waiting if i.soon => (i.rel.clone(), None, None),
            Load::Waiting => (i.rel.clone(), Some(("読み込み中…".to_string(), false)), None),
            Load::Done(info) => (i.rel.clone(), None, Some(info.clone())),
            Load::Failed(_) => (i.rel.clone(), Some((NO_PREVIEW.to_string(), true)), i.facts.clone()),
            Load::Text(_) => (i.rel.clone(), None, None),
            Load::Online => (i.rel.clone(), Some(("オンラインのみのファイルかもしれません。表示するとダウンロードします".to_string(), false)), None),
        }) else {
            return div().into_any_element();
        };
        let online = matches!(self.quick.item.as_ref().map(|i| &i.load), Some(Load::Online));
        let Some(entry) = self.entry(&rel).cloned() else { return div().into_any_element() };
        let failed = matches!(&message, Some((_, true)));
        let why = match self.quick.item.as_ref().map(|i| &i.load) {
            Some(Load::Failed(w)) if !w.is_empty() => Some(w.clone()),
            _ => None,
        };
        // Stand-in until the viewer has drawn the real thing on top.
        let t = th();
        let (all_w, all_h) = (f32::from(window.viewport_size().width) / t.scale, f32::from(window.viewport_size().height) / t.scale);
        let (w, h) = ((all_w * 0.8).max(800.0).min(all_w - 32.0), ((all_h - 40.0) * 0.86).max(470.0).min(all_h - 40.0 - 24.0));
        let side = f32::from(s((w - FACTS_W).min(h - TOOLS_H) - 24.0)).max(64.0);
        let read = self.quick.text().cloned();
        let picture = (read.is_none() && (!failed || entry.thumb == ThumbState::Ready)).then(|| self.picture(&entry, side, window.scale_factor()));
        // With nothing behind it, what it says is all there is to see.
        let alone = failed && picture.is_none();
        let (hwnd, placed) = (self.quick.hwnd, self.quick.placed.clone());
        let place = canvas(
            move |b, window, _| {
                let s = window.scale_factor();
                let at = [b.left(), b.top(), b.size.width, b.size.height].map(|v| (f32::from(v) * s).round() as i32);
                if hwnd != 0 && placed.get() != at {
                    placed.set(at);
                    let flags = SWP_NOZORDER | SWP_NOACTIVATE | SWP_ASYNCWINDOWPOS;
                    let _ = unsafe { SetWindowPos(HWND(hwnd as *mut _), None, at[0], at[1], at[2], at[3], flags) };
                }
            },
            |_, _, _, _| {},
        );
        let view = div()
            .flex_1()
            .min_h_0()
            .relative()
            .overflow_hidden()
            .bg(rgb(t.quick))
            .children(picture.map(|p| {
                let p = div().size(px(side)).flex_none().child(p);
                div().absolute().size_full().flex().items_center().justify_center().child(p)
            }))
            .children(message.map(|(m, bad)| {
                let label = div().max_w(relative(0.9)).px(s(12.0)).py(s(6.0)).rounded(s(4.0)).when(!alone, |d| d.bg(rgb(th().band))).when(alone, |d| d.text_size(s(28.0))).text_color(rgb(if bad { th().text } else { th().dim })).child(div().text_center().child(m))
                    .children(why.map(|w| div().text_center().text_size(s(th().size_small)).quiet(th().dim).child(w)));
                div().absolute().size_full().flex().flex_col().items_center().gap(s(8.0)).when(alone, |d| d.justify_center()).when(!alone, |d| d.justify_end().pb(s(24.0))).child(label).when(online, |d| {
                    let rel = rel.clone();
                    d.child(button("fetch", "ダウンロードして表示").on_click(cx.listener(move |m, _, _, cx| {
                        m.outside.fetch(&rel);
                        m.look_at(&rel, false, cx);
                    })))
                }).when(failed, |d| {
                    let rel = rel.clone();
                    d.child(button("open-with", "プログラムから開く").debug_selector(|| "open-with".into()).on_click(cx.listener(move |m, e: &ClickEvent, w, cx| {
                        m.find_apps(&rel, cx);
                        m.open_context(super::context::On::OpenWith, vec![rel.clone()], e.position(), w, cx);
                    })))
                })
            }))
            .map(|d| match read {
                Some(x) => d.child(self.text_view(x, cx)),
                None => d.child(place.absolute().size_full()),
            });
        // Inset, so that the square viewer window leaves the panel's round corners alone.
        let stage = div().flex_1().min_w_0().h_full().flex().flex_col().bg(rgb(t.quick)).rounded_l(s(9.0))
            // Other files have no tools.
            .children(self.quick_strip(cx))
            .when(entry.is_picture() || entry.kind == Kind::Mesh, |d| d.child(self.quick_tools(&entry, info.as_ref(), self.quick_parts().is_some(), cx)))
            .child(div().flex_1().min_h_0().p(s(4.0)).flex().flex_col().child(view));
        let panel = div()
            .w(s(w))
            .h(s(h))
            .flex()
            .bg(rgb(t.preview))
            .border_1()
            .border_color(rgb(t.popup_edge))
            .rounded(s(10.0))
            .shadow_lg()
            .occlude()
            .text_size(s(t.size_list))
            .child(stage)
            .child(self.quick_facts(&entry, info, cx));
        deferred(
            div()
                .id("quick")
                .absolute()
                .size_full()
                .top_0()
                .left_0()
                .flex()
                .items_center()
                .justify_center()
                .bg(rgba(0x00000099))
                .occlude()
                // The end of a hasty double click that has just opened it is not meant to close it.
                .on_mouse_down(MouseButton::Left, cx.listener(|m, e: &MouseDownEvent, _, cx| {
                    if e.click_count == 1 {
                        m.close_quick(cx)
                    }
                }))
                .child(panel.on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())),
        )
        .into_any_element()
    }

    /// The pictures of a set, above everything about the one that is seen.
    fn quick_strip(&self, cx: &mut Context<Self>) -> Option<Div> {
        let (t, (parts, at)) = (th(), self.quick_parts()?);
        let parts = parts.into_iter().enumerate().map(|(n, (rel, role))| {
            let (d, on) = segment(("part", n), role, n == at, false);
            let name = rel.rsplit('/').next().unwrap_or(&rel).to_string();
            (d.debug_selector(move || format!("part-{n}")).tooltip(super::frame::tip(name)).on_click(cx.listener(move |m, _, w, cx| m.quick_part(n, w, cx))), on)
        }).collect();
        Some(div().h(s(TOOLS_H)).flex_none().flex().items_center().px(s(10.0)).bg(rgb(t.side)).rounded_tl(s(9.0)).child(joined(parts)))
    }

    /// Above the picture: nothing can be drawn on top of it.
    fn quick_tools(&self, e: &Entry, info: Option<&Info>, below: bool, cx: &mut Context<Self>) -> Div {
        let t = th();
        let o = self.quick.opts;
        let on = |b: Stateful<Div>, active: bool| b.when(active, |b| b.bg(rgb(t.selected)).border_color(rgb(t.accent)));
        let mut bar = div().h(s(TOOLS_H)).flex_none().flex().items_center().gap(s(4.0)).px(s(10.0)).bg(rgb(t.side)).when(!below, |d| d.rounded_tl(s(9.0))).border_b_1().border_color(rgb(t.edge));
        let gap = || div().w(s(8.0)).flex_none();
        let mut help = "";
        if e.is_picture() {
            for (n, label) in ["RGB", "R", "G", "B", "A"].into_iter().enumerate() {
                let b = button(("channel", n), label).when(n == 0, |d| d.debug_selector(|| "channels".into())).on_click(cx.listener(move |m, _, _, cx| m.set_opts(|o| o.channel = n as u8, cx)));
                bar = bar.child(on(b, o.channel == n as u8));
            }
            let ev = format!("明るさ {:+.1}", o.ev);
            bar = bar
                .child(gap())
                .child(button("darker", "−").on_click(cx.listener(|m, _, _, cx| m.set_opts(|o| o.ev -= 0.5, cx))))
                .child(on(button("ev", ev), o.ev != 0.0).on_click(cx.listener(|m, _, _, cx| m.set_opts(|o| o.ev = 0.0, cx))))
                .child(button("brighter", "＋").on_click(cx.listener(|m, _, _, cx| m.set_opts(|o| o.ev += 0.5, cx))))
                .child(gap())
                .child(on(button("tiles", format!("タイル {0}×{0}", o.tiles)), o.tiles > 1).on_click(cx.listener(|m, _, _, cx| m.set_opts(|o| o.tiles = o.tiles % 3 + 1, cx))))
                .child(button("fit", "全体").on_click(cx.listener(|m, _, _, _| m.quick.send(&Cmd::Fit))))
                .child(button("actual", "100%").on_click(cx.listener(|m, _, _, _| m.quick.send(&Cmd::ActualSize))));
            if info.is_some_and(|i| i.small) {
                help = words::SMALL_PICTURE;
            }
            if let Some(n) = self.pages() {
                let wide = s(n.to_string().len() as f32 * 14.5 + 26.0);
                bar = bar.child(gap())
                    .child(icon_button("page-back", "left", words::PAGE_BACK, false).on_click(cx.listener(|m, _, _, cx| m.page_by(-1, cx))))
                    .child(div().flex_none().w(wide).flex().justify_center().font(t.mono.clone()).text_size(s(t.size_small)).text_color(rgb(t.item)).debug_selector(|| "pages".into()).child(listing::fill(words::FRAME, &[&(self.quick.page + 1), &n])))
                    .child(icon_button("page-next", "right", words::PAGE_NEXT, false).on_click(cx.listener(|m, _, _, cx| m.page_by(1, cx))));
                if matches!(self.quick.item.as_ref().map(|i| &i.load), Some(Load::Waiting)) {
                    help = words::PAGE_COMES;
                }
            }
            if let Some(n) = self.film() {
                let f = self.quick.film;
                // As wide as it ever gets, so that nothing moves beside it.
                let wide = s(n.to_string().len() as f32 * 14.5 + 26.0);
                bar = bar.child(gap())
                    .child(icon_button("film-back", "frame-back", words::FRAME_BACK, false).on_click(cx.listener(|m, _, _, cx| m.film_by(-1, cx))))
                    .child(icon_button("film-play", if f.on { "pause" } else { "play" }, if f.on { words::STOP } else { words::PLAY }, false).debug_selector(|| "film-play".into()).on_click(cx.listener(|m, _, _, cx| m.play_film(cx))))
                    .child(icon_button("film-next", "frame-next", words::FRAME_NEXT, false).on_click(cx.listener(|m, _, _, cx| m.film_by(1, cx))))
                    .child(div().flex_none().w(wide).flex().justify_center().font(t.mono.clone()).text_size(s(t.size_small)).text_color(rgb(t.item)).child(listing::fill(words::FRAME, &[&f.frame, &n])));
            }
        } else if e.kind == Kind::Mesh {
            // As above the picture of the window for models.
            let (st, bare) = (&self.quick.stage, info.is_some_and(|i| !i.colors));
            let uv = st.look == Look::Uv;
            let mut looks: Vec<_> = paints(true).into_iter().map(|(id, word, paint)| {
                let off = paint == Paint::Colors && bare;
                let now = !uv && !off && (st.paint == paint || paint == Paint::Clay && st.paint == Paint::Colors && bare);
                let (d, now) = segment(id, word, now, off);
                let d = d.px(s(7.0)).debug_selector(move || format!("quick-{id}"));
                (if off { d } else { d.on_click(cx.listener(move |m, _, _, cx| m.set_stage(|s| (s.look, s.paint) = (Look::Lit, paint), cx))) }, now)
            }).collect();
            let (d, now) = segment("uv", words::UV, uv, false);
            looks.push((d.px(s(7.0)).on_click(cx.listener(|m, _, _, cx| m.set_stage(|s| s.look = Look::Uv, cx))), now));
            bar = bar.h_auto().min_h(s(TOOLS_H)).py(s(4.0)).flex_wrap().child(joined(looks))
                .child(check("wire", words::WIRE, st.wire).when(uv, |d| d.opacity(0.4)).on_click(cx.listener(|m, _, _, cx| m.set_stage(|s| s.wire = !s.wire, cx)))).child(gap()).child(button("fit", "視点を戻す").on_click(cx.listener(|m, _, _, _| m.quick.send(&Cmd::Fit))))
                .child(button("open-model", "3D ビューアで開く").on_click({
                    let rel = e.rel.clone();
                    cx.listener(move |m, _, _, cx| m.open_model(&rel, cx))
                }));
            help = match (uv, info) {
                (true, Some(i)) if i.uv_sets == 0 => words::NO_UV,
                (true, _) => "青: 表向き　橙: 反転した面",
                _ => "",
            };
        }
        bar.child(text(help).flex_1().min_w_0().text_right().text_size(s(t.size_small)).quiet(t.faint))
    }

    fn quick_facts(&self, e: &Entry, info: Option<Info>, cx: &mut Context<Self>) -> Div {
        let t = th();
        let place = self.open.as_ref().map_or(String::new(), |o| o.project.display_path(e.rel.rsplit_once('/').map_or("", |(d, _)| d), self.prefs.full_paths));
        // Each part stands by itself, with room between them.
        let kind = if e.kind == Kind::Other { kind_name(e) } else { format!("{}（{}）", kind_name(e), e.ext().to_uppercase()) };
        let mut parts: Vec<Vec<(&'static str, String)>> = vec![vec![("種類", kind), ("場所", place), ("サイズ", listing::file_size(e.size)), ("更新日時", local_time(e.mtime))]];
        let read = self.quick.text().cloned();
        parts.extend(read.as_ref().map(|x| super::reader::text_facts(x)));
        // What the thumbnail worker knows already stands in until the viewer has read the file.
        let i = info.unwrap_or_else(|| Info {
            width: e.meta.width.unwrap_or(0), height: e.meta.height.unwrap_or(0), bits: e.meta.bits.unwrap_or(0) as _, channels: e.meta.channels.unwrap_or(0) as _, float: e.meta.float,
            triangles: e.meta.triangles.unwrap_or(0), vertices: e.meta.vertices.unwrap_or(0), parts: e.meta.parts.unwrap_or(0), materials: u32::MAX, ..Default::default()
        });
        if e.is_picture() && i.width > 0 {
            let mut v = match &i.tones {
                Some(t) => tone_facts(t),
                // Made of lines: it has as many pixels as somebody wants.
                None if i.page.is_some() => page_facts(i.page.unwrap_or_default()),
                None if i.small => vec![(words::RESOLUTION, format!("{} × {}", i.width, i.height))],
                None => vec![(words::RESOLUTION, format!("{} × {}", i.width, i.height)), (words::BIT_DEPTH, depth(i.bits, i.float, i.channels)), (words::SPACE, "…".into())],
            };
            if i.page.is_none() {
                v.push(("表示倍率", format!("{:.0}%", self.quick.zoom * 100.0)));
            }
            parts.push(v);
        }
        if e.kind == Kind::Mesh && (i.triangles > 0 || i.curves > 0 || i.points > 0) {
            parts.extend(i.size.map(|s| dimensions(s, i.meters)));
            let counts = [("三角形", i.triangles), (words::CURVES, i.curves as u64), (words::POINTS, i.points), ("頂点", if i.points == i.vertices { 0 } else { i.vertices })];
            parts.push(counts.into_iter().filter(|c| c.1 > 0).map(|(w, n)| (w, listing::thousands(n))).collect());
            let known = i.materials != u32::MAX;
            parts.push(vec![
                ("マテリアル", if known { i.materials.to_string() } else { "…".into() }),
                ("UV", match i.uv_sets {
                    _ if !known => "…".into(),
                    0 => "なし".into(),
                    n => format!("{n} セット"),
                }),
                ("メッシュ数", i.parts.to_string()),
            ]);
        }
        if let Some(t) = i.takes.first() {
            // The frames of a picture are counted, those of a model measure time.
            let first = super::play::length(&Take { start: t.start - i32::from(i.width > 0), ..t.clone() }, i.fps);
            parts.push(vec![("アニメーション", if i.takes.len() > 1 { format!("{} 本。最初は {first}", i.takes.len()) } else { first })]);
        }
        let group = || div().flex_none().flex().flex_col().gap(s(6.0));
        let row = |(k, v): (&'static str, String)| {
            let v = if k == "場所" { path_text(&v).into_any_element() } else { v.into_any_element() };
            div().flex().gap(s(8.0)).child(div().w(s(84.0)).flex_none().quiet(t.faint).child(k))
                .child(div().flex_1().min_w_0().pt(s(1.0)).font(t.mono.clone()).text_size(s(t.size_small)).text_color(rgb(t.item)).child(v))
        };
        let title = |x: &'static str| div().text_size(s(t.size_small)).font_weight(FontWeight::SEMIBOLD).text_color(rgb(t.heading)).child(x);
        let mut rows: Vec<Div> = parts.into_iter().map(|p| group().children(p.into_iter().map(row))).collect();
        rows.extend(i.tones.as_ref().map(|x| group().child(title(words::HISTOGRAM)).child(chart(x, self.quick.opts.channel)).children(tone_range(x).into_iter().map(row))));
        if let Some(r) = self.end_row(e).map(Self::channels).filter(|c| !c.is_empty()) {
            rows.push(group().child(title(words::CHANNELS)).children(r.into_iter().map(row)));
        }
        // Only their names: where the pictures are and what is in them is told in the window for models.
        let names = i.slots.iter().map(|x| name_text(if x.name.is_empty() { words::NO_NAME } else { &x.name }).text_size(s(t.size_small)).text_color(rgb(t.item)));
        rows.extend((!i.slots.is_empty()).then(|| group().child(title(words::MATERIALS)).children(names)));
        let help: &[&str] = match e.kind {
            _ if e.is_picture() => &["ドラッグ　移動", "ホイール　拡大・縮小", "R G B A　チャンネル", "T　タイル表示", "[ ]　明るさ", "F　全体　　1　等倍"],
            Kind::Mesh => &["左ドラッグ　回転", "中ドラッグ　移動", "ホイール　ズーム", "L　Lit　　T　テクスチャ　　U　UV", "W　ワイヤー", "F　視点を戻す", "Enter　3D ビューアで開く"],
            _ if read.is_some() => &words::TEXT_KEYS,
            _ => &[],
        };
        let film: &[&str] = if self.film().is_some() { &["P　再生・停止", ", .　前後のフレーム"] } else if self.pages().is_some() { &[words::PAGE_KEYS] } else { &[] };
        let turn: &[&str] = if self.quick_parts().is_some() { &["↑ ↓　セットの中の画像"] } else { &[] };
        let help: Vec<_> = help.iter().chain(film).chain(turn).chain(&["← →　前後のアセット", "Space / Esc　閉じる"]).copied().collect();
        // The picture is another window that nothing can be drawn over: the text stays in this column.
        let help = self.help_in("quick-help", "クイックルックの操作", &help, FACTS_W - 24.0, true, cx);
        div().w(s(FACTS_W)).flex_none().h_full().flex().flex_col().border_l_1().border_color(rgb(t.edge))
            .child(
                div().flex_none().flex().items_start().gap(s(4.0)).pl(s(14.0)).pr(s(6.0)).pt(s(8.0)).pb(s(6.0))
                    .child(div().flex_1().min_w_0().pt(s(3.0)).text_size(s(14.0)).font_weight(FontWeight::SEMIBOLD).text_color(rgb(t.strong)).child(name_text(e.name())))
                    .child(help)
                    .child(icon_button("close-quick", "close", "閉じる（Space / Esc）", false).on_click(cx.listener(|m, _, _, cx| m.close_quick(cx)))),
            )
            .child(div().id("quick-facts").flex_1().min_h_0().overflow_y_scroll().flex().flex_col().gap(s(14.0)).px(s(14.0)).py(s(6.0)).children(rows))
    }
}

/// Width (X), height (Y) and depth (Z), one below the other.
fn dimensions(s: [f32; 3], meters: bool) -> Vec<(&'static str, String)> {
    let largest = s.iter().copied().fold(0.0, f32::max);
    let (f, unit) = match meters {
        true if largest < 1.0 => (100.0, " cm"),
        true => (1.0, " m"),
        false => (1.0, ""),
    };
    let mut v: Vec<_> = [words::WIDTH, words::HEIGHT, words::DEPTH].into_iter().zip(s).map(|(w, v)| {
        let v = v * f;
        (w, if v >= 100.0 { format!("{v:.0}{unit}") } else { format!("{v:.2}{unit}") })
    }).collect();
    if !meters {
        v.push(("単位", "情報なし".into()));
    }
    v
}

fn page_facts(size: [f32; 2]) -> Vec<(&'static str, String)> {
    let n = |v: f32| format!("{:.1}", v).trim_end_matches(".0").to_string();
    vec![(words::PAGE, listing::fill(words::PAGE_SIZE, &[&n(size[0]), &n(size[1])]))]
}

#[cfg(test)]
mod tests {
    use super::{dimensions, page_facts};

    #[test]
    fn pages_are_readable() {
        let of = |s| page_facts(s).into_iter().map(|(k, v)| format!("{k} {v}")).collect::<Vec<_>>();
        assert_eq!(of([841.89, 1920.0]), ["アートボード 841.9 × 1920 px"]);
    }

    #[test]
    fn sizes_are_readable() {
        let of = |s, m| dimensions(s, m).into_iter().map(|(k, v)| format!("{k} {v}")).collect::<Vec<_>>();
        assert_eq!(of([12.5, 3.0, 0.25], true), ["幅 12.50 m", "高さ 3.00 m", "奥行 0.25 m"]);
        assert_eq!(of([0.5, 0.25, 0.1], true), ["幅 50.00 cm", "高さ 25.00 cm", "奥行 10.00 cm"]);
        assert_eq!(of([250.4, 1.0, 1.0], false), ["幅 250", "高さ 1.00", "奥行 1.00", "単位 情報なし"]);
    }
}
