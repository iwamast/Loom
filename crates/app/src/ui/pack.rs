//! The window in which channels are packed. It stays in front of the main window, as pictures are dragged from there. What
//! belongs where is in `crate::pack`; reading, making and writing happen beside the drawing.
use super::frame::{button, choice, icon_button, text, tip, window_button};
use super::panel::{check, joined, segment};
use super::setup::{plain, say, strong, way};
use super::*;
use crate::listing::fill;
use crate::pack::{self, Idle, LETTERS, Pic, Pics, Place, Plan, SIZES, Slot, Small, State, Take};
use clio_catalog::{Ends, Holds};
use clio_files::fresh::{self, Not, Stamp};
use clio_media::pack::{Why, make, preview};
use std::path::Path;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Condvar, Mutex};
use windows::Win32::Foundation::HWND;
use windows::Win32::UI::WindowsAndMessaging::{GWLP_HWNDPARENT, SetWindowLongPtrW};

const SIZE: (f32, f32) = (720.0, 700.0);
const SIZE_MANY: (f32, f32) = (960.0, 700.0);
const LIST: f32 = 220.0;
/// From this width on, what comes out is at the right.
const BESIDE: f32 = 960.0;
/// Narrower than this, each row takes two lines.
const TWO_LINES: f32 = 680.0;
/// Longer side of what is kept of a picture to see what comes out, and where there are many of them.
const KEPT: u32 = 1024;
const KEPT_MANY: u32 = 512;
/// So many pictures are read at a time, and no more than this is in memory for it, unless it is one alone.
const READERS: usize = 3;
const ROOM: u64 = 1 << 30;
/// Before that it is not worth to be told.
const SHOW_AFTER: Duration = Duration::from_secs(1);

#[derive(Clone, Copy, Debug, PartialEq)]
enum Menu {
    Kind,
    Size,
    Holds(usize),
}

/// Where something would land that is let go now.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(super) enum Over {
    Row(usize),
    All,
}

#[derive(Clone, Copy, Debug, PartialEq)]
enum From {
    Row(usize),
    Idle(usize),
}

/// A picture on its way from one row to another.
struct Held {
    from: From,
    name: String,
}

struct Ghost(String);

impl Render for Ghost {
    fn render(&mut self, _: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
        let t = th();
        div().px(s(8.0)).py(s(4.0)).rounded(s(t.r_button)).bg(rgb(t.raised)).border_1().border_color(rgb(t.accent)).text_color(rgb(t.strong)).text_size(s(t.size_list)).font(t.font.clone()).child(self.0.clone())
    }
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub(super) enum Ask {
    Replace,
    Close,
}

struct Saving {
    stop: Arc<AtomicBool>,
    done: usize,
    total: usize,
    name: String,
    since: std::time::Instant,
    /// The window goes when it is over.
    closing: bool,
}

/// One that is to be made, with everything that is needed for it.
struct Work {
    job: usize,
    name: String,
    recipe: pack::Recipe,
    to: PathBuf,
    replace: Option<Stamp>,
}

enum News {
    Begun(usize, String),
    Over(usize, Result<PathBuf, String>),
}

/// What the picture that is seen was made from.
type Key = (Vec<(usize, Option<Take>, bool, u32)>, (u32, u32));

type Pixels4 = ((u32, u32), Vec<[u8; 4]>);

pub(super) struct PackWindow {
    main: WeakEntity<Main>,
    home: AnyWindowHandle,
    pub focus: FocusHandle,
    hwnd: isize,
    ends: Ends,
    pub plan: Plan,
    /// What it was before each change, and which changes go together.
    undo: Vec<(Option<(&'static str, usize)>, Plan)>,
    pub pics: Pics,
    /// What the files were like when they were read.
    stamps: HashMap<PathBuf, Option<Stamp>>,
    /// Still to be read, the next one last.
    queue: Vec<PathBuf>,
    reading: usize,
    /// For each of the new files.
    pub places: Vec<(PathBuf, Place)>,
    place_round: u64,
    /// How often the disk is being asked just now.
    looking: usize,
    pub states: Vec<State>,
    name: Entity<input::TextInput>,
    end: Entity<input::TextInput>,
    values: [Entity<input::TextInput>; 4],
    menu: Option<Menu>,
    /// The list that the press of now has closed.
    menu_shut: Option<Menu>,
    pub over: Option<Over>,
    /// The row that what is dragged comes from: it gets what is in the other.
    held: Option<usize>,
    bounds: Rc<Cell<[Bounds<Pixels>; 4]>>,
    /// The row that was clicked.
    row: Option<usize>,
    /// None for the colour, or which of the channels is seen.
    view: Option<usize>,
    sketch: Option<Key>,
    sketch_round: u64,
    pixels: Option<Pixels4>,
    picture: Option<Arc<RenderImage>>,
    gone: Vec<Arc<RenderImage>>,
    saving: Option<Saving>,
    /// The same for the main window.
    busy: Rc<Cell<bool>>,
    pub ask: Option<Ask>,
    /// What could not be made the last time, and something to say once.
    failed: HashMap<usize, String>,
    said: Option<String>,
    only_bad: bool,
    pub errors: Entity<ErrorBox>,
    scroll: ScrollHandle,
}

impl Main {
    /// Opens the window with these pictures in it. None: as it is, or empty.
    pub(super) fn open_pack(&mut self, pictures: Option<Vec<PathBuf>>, cx: &mut Context<Self>) {
        let Some(o) = &self.open else { return };
        let (root, here) = (o.project.root.clone(), o.project.abs(&self.tabs.cur().p.folder));
        self.close_quick(cx);
        if let Some(h) = self.pack {
            let again = pictures.clone();
            let r = h.update(cx, |w, window, cx| {
                if let Some(p) = again {
                    w.fill(p, here.clone(), window, cx);
                }
                window.activate_window();
            });
            if r.is_ok() {
                return;
            }
            self.pack = None;
        }
        if self.pack_coming {
            return;
        }
        self.pack_coming = true;
        let plan = Plan::new(pictures.unwrap_or_default(), &self.ends, root, here, None);
        let (main, home, hwnd, ends, busy) = (cx.entity().downgrade(), self.home, self.hwnd, self.ends.clone(), self.packing.clone());
        let options = WindowOptions {
            window_bounds: Some(crate::place(self.layout.pack, if plan.many() { SIZE_MANY } else { SIZE }, cx)),
            window_min_size: Some(size(px(560.0), px(440.0))),
            titlebar: Some(TitlebarOptions { title: Some(words::PACK.into()), appears_transparent: true, ..Default::default() }),
            ..Default::default()
        };
        let opening = cx.open_window(options, move |window, cx| cx.new(|cx| PackWindow::new(main, home, hwnd, ends, busy, plan, window, cx)));
        cx.spawn(async move |this, cx| {
            let r = opening.await;
            let new = r.as_ref().ok().copied();
            let kept = this.update(cx, |m, cx| {
                cx.notify();
                let wanted = std::mem::take(&mut m.pack_coming);
                match r {
                    Err(e) => m.error = Some(format!("{}: {e:#}", words::PACK_NO_WINDOW)),
                    Ok(h) if wanted => m.pack = Some(h),
                    // Another project was opened meanwhile.
                    Ok(_) => return false,
                }
                true
            });
            if let (Some(h), false) = (new, kept.unwrap_or(false)) {
                let _ = h.update(cx, |_, window, _| window.remove_window());
            }
        })
        .detach();
    }

    /// The pictures among what is selected, or nothing in it.
    pub(super) fn pack_chosen(&mut self, cx: &mut Context<Self>) {
        let rels = self.selection();
        let all = !rels.is_empty() && rels.iter().all(|r| self.entry(r).is_some_and(|e| e.kind == Kind::Image));
        self.pack_rels(if all { rels } else { vec![] }, cx);
    }

    pub(super) fn pack_rels(&mut self, rels: Vec<String>, cx: &mut Context<Self>) {
        let Some(o) = &self.open else { return };
        let v: Vec<PathBuf> = rels.iter().map(|r| o.project.abs(r)).collect();
        self.open_pack((!v.is_empty()).then_some(v), cx);
    }

    pub(super) fn close_pack(&mut self, cx: &mut App) {
        self.pack_coming = false;
        if let Some(h) = self.pack.take() {
            let _ = h.update(cx, |w, window, _| {
                w.halt();
                window.remove_window()
            });
        }
    }

    /// Stops what is being made, for the program to end.
    pub(super) fn stop_pack(&mut self, cx: &mut App) {
        if let Some(h) = self.pack {
            let _ = h.update(cx, |w, _, _| w.halt());
        }
    }

    fn pack_done(&mut self, note: String, window: &mut Window, cx: &mut Context<Self>) {
        (self.error, self.note) = (None, Some(note));
        self.quit_if_done(window);
        cx.notify();
    }
}

/// Lets through what fits into memory.
struct Gate {
    used: Mutex<u64>,
    free: Condvar,
}

static GATE: Gate = Gate { used: Mutex::new(0), free: Condvar::new() };

fn read(p: &Path, max: u32) -> (Option<Stamp>, Pic) {
    let was = fresh::stamp(p);
    let no = |t: &str| Pic::Failed(t.into());
    let r = match clio_media::places::online(p) {
        None => no(words::PACK_GONE),
        Some(true) => no(words::IMAGE_ONLINE),
        Some(false) => {
            let need = clio_media::tex::decoded_size(p).unwrap_or(0);
            let mut used = GATE.used.lock().unwrap();
            while *used > 0 && *used + need > ROOM {
                used = GATE.free.wait(used).unwrap();
            }
            *used += need;
            drop(used);
            // A broken file must not take the others with it.
            let r = std::panic::catch_unwind(|| Small::read(p, max));
            *GATE.used.lock().unwrap() -= need;
            GATE.free.notify_all();
            match r {
                Ok(Ok(i)) => Pic::Ready(Arc::new(i)),
                Ok(Err(e)) => {
                    log(|| format!("pack: {}: {e:#}", p.display()));
                    no(if clio_media::is_busy(&e) { words::BUSY } else { words::PACK_BROKEN })
                }
                Err(_) => no(words::PACK_BROKEN),
            }
        }
    };
    (was, r)
}

fn work(w: &Work, stop: &AtomicBool) -> Result<PathBuf, String> {
    let of = |n: usize, t: &str| fill(t, &[&LETTERS[n]]);
    let r = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| fresh::put(&w.to, w.replace, |p| make(&w.recipe, p, stop))));
    let Ok(r) = r else { return Err(fill(words::PACK_FAILED, &[&words::PACK_BROKEN])) };
    r.map(|r| r.0).map_err(|e| match e {
        Not::NoFolder => words::PACK_NO_FOLDER.into(),
        Not::Changed => words::PACK_CHANGED.into(),
        Not::Failed(e) => fill(words::PACK_FAILED, &[&e]),
        Not::Made(Why::Stopped) => String::new(),
        Not::Made(Why::Unread(n, _)) => of(n, words::PACK_UNREAD),
        Not::Made(Why::Shape(n, _)) => of(n, words::PACK_SHAPE),
        Not::Made(Why::NoAlpha(n)) => of(n, words::PACK_TAKE),
        Not::Made(Why::Unwritten(e)) => {
            let io = e.chain().find_map(|c| c.downcast_ref::<std::io::Error>().map(clio_files::win::why_io));
            fill(words::PACK_FAILED, &[&io.unwrap_or_else(|| format!("{e:#}"))])
        }
    })
}

fn input(window: &Window, cx: &mut Context<PackWindow>, heard: impl Fn(&mut PackWindow, String, &mut Window, &mut Context<PackWindow>) + 'static) -> Entity<input::TextInput> {
    let i = cx.new(input::TextInput::new);
    i.update(cx, |i, _| i.focus = i.focus.clone().tab_index(0).tab_stop(true));
    cx.subscribe_in(&i, window, move |m, i, _: &input::Changed, window, cx| {
        let t = i.read(cx).text().to_string();
        heard(m, t, window, cx);
    })
    .detach();
    i
}

impl PackWindow {
    #[allow(clippy::too_many_arguments)]
    fn new(main: WeakEntity<Main>, home: AnyWindowHandle, owner: isize, ends: Ends, busy: Rc<Cell<bool>>, plan: Plan, window: &mut Window, cx: &mut Context<Self>) -> Self {
        let hwnd = match HasWindowHandle::window_handle(window).map(|h| h.as_raw()) {
            Ok(RawWindowHandle::Win32(h)) => h.hwnd.get(),
            _ => 0,
        };
        // Windows keeps it in front of that window, and of no other.
        if hwnd != 0 && owner != 0 {
            unsafe { SetWindowLongPtrW(HWND(hwnd as *mut _), GWLP_HWNDPARENT, owner) };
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
            cx.defer(move |cx| drop(main.update(cx, |m, _| m.layout.pack = Some(b))));
        })
        .detach();
        // Back from another program, where the pictures may have been changed.
        cx.observe_window_activation(window, |m, w, cx| if w.is_window_active() { m.look_again(w, cx) }).detach();
        let me = cx.entity().downgrade();
        window.on_window_should_close(cx, move |_, cx| me.update(cx, |m, cx| m.may_close(cx)).unwrap_or(true));
        let name = input(window, cx, |m, t, w, cx| if t != m.plan.stem(m.plan.job(), &m.ends) { m.change(Some("name"), w, cx, |p, _| p.job_mut().stem = Some(t)) });
        let end = input(window, cx, |m, t, w, cx| if t != m.plan.end { m.change(Some("end"), w, cx, |p, _| p.end = t) });
        let values = [0, 1, 2, 3].map(|n| input(window, cx, move |m, t, w, cx| {
            if t != m.plan.job().rows[n].value_text(n, m.plan.kind.as_ref()) {
                m.change(Some(["r", "g", "b", "a"][n]), w, cx, |p, _| p.job_mut().rows[n].value = Some(t))
            }
        }));
        let errors = cx.new(ErrorBox::new);
        let mut w = Self {
            main, home, focus, hwnd, ends, plan, undo: vec![], pics: HashMap::new(), stamps: HashMap::new(), queue: vec![], reading: 0, places: vec![], place_round: 0, looking: 0, states: vec![],
            name, end, values, menu: None, menu_shut: None, over: None, held: None, bounds: Default::default(), row: None, view: None, sketch: None, sketch_round: 0, pixels: None, picture: None, gone: vec![],
            saving: None, busy, ask: None, failed: HashMap::new(), said: None, only_bad: false, errors, scroll: ScrollHandle::new(),
        };
        w.refresh(window, cx);
        w
    }

    fn halt(&mut self) {
        if let Some(s) = &self.saving {
            s.stop.store(true, Ordering::Relaxed);
        }
    }

    /// Other pictures in place of those that are here, which can come back.
    fn fill(&mut self, pictures: Vec<PathBuf>, here: PathBuf, window: &mut Window, cx: &mut Context<Self>) {
        self.change(None, window, cx, |p, e| *p = Plan::new(pictures, e, p.root.clone(), here, Some(p)));
    }

    /// The only way for the plan to change. With a name, it goes together with the one before of that name.
    fn change(&mut self, name: Option<&'static str>, window: &mut Window, cx: &mut Context<Self>, f: impl FnOnce(&mut Plan, &Ends)) {
        if self.saving.is_some() {
            return cx.notify();
        }
        let was = self.plan.clone();
        f(&mut self.plan, &self.ends);
        self.said = None;
        if was != self.plan {
            let name = name.map(|n| (n, was.at));
            if name.is_none() || self.undo.last().is_none_or(|u| u.0 != name) {
                self.undo.push((name, was));
            }
            self.failed.clear();
        }
        self.refresh(window, cx);
    }

    fn take_back(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.saving.is_some() {
            return;
        }
        if let Some((_, p)) = self.undo.pop() {
            self.plan = p;
            (self.said, self.menu) = (None, None);
            self.failed.clear();
            self.refresh(window, cx);
        }
    }

    /// Everything that follows from the plan.
    fn refresh(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let (stem, end) = (self.plan.stem(self.plan.job(), &self.ends), self.plan.end.clone());
        let values: Vec<String> = self.plan.job().rows.iter().enumerate().map(|(n, r)| r.value_text(n, self.plan.kind.as_ref())).collect();
        for (i, t) in [(&self.name, stem), (&self.end, end)].into_iter().chain(self.values.iter().zip(values)) {
            if i.read(cx).text() != t {
                i.update(cx, |i, cx| i.set_text(&t, cx));
            }
        }
        // First those of what is seen, from the end of the queue.
        let at = self.plan.at;
        let order = self.plan.jobs.iter().enumerate().filter(|j| j.0 != at).map(|j| j.1).chain([self.plan.job()]);
        for p in order.flat_map(|j| j.pictures()).cloned().collect::<Vec<_>>() {
            if !self.pics.contains_key(&p) {
                self.pics.insert(p.clone(), Pic::Waiting);
                self.queue.push(p);
            } else if let Some(i) = self.queue.iter().position(|q| *q == p) {
                let p = self.queue.remove(i);
                self.queue.push(p);
            }
        }
        // Not everything that was ever in this window.
        let used: HashSet<&PathBuf> = self.plan.jobs.iter().flat_map(|j| j.pictures()).collect();
        if self.pics.len() > used.len() + 32 {
            self.pics.retain(|p, _| used.contains(p));
            self.stamps.retain(|p, _| used.contains(p));
            self.queue.retain(|p| used.contains(p));
        }
        self.read_on(window, cx);
        self.find_places(window, cx);
        self.judge(window, cx);
    }

    fn read_on(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let max = if self.plan.many() { KEPT_MANY } else { KEPT };
        while self.reading < READERS {
            let Some(p) = self.queue.pop() else { break };
            self.reading += 1;
            let path = p.clone();
            let job = cx.background_executor().spawn(async move { read(&path, max) });
            cx.spawn_in(window, async move |this, cx| {
                let (stamp, pic) = job.await;
                let _ = this.update_in(cx, |m, w, cx| {
                    m.reading -= 1;
                    m.stamps.insert(p.clone(), stamp);
                    m.pics.insert(p, pic);
                    m.read_on(w, cx);
                    m.judge(w, cx);
                });
            })
            .detach();
        }
    }

    /// Reads again what was changed since.
    fn look_again(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let all: Vec<(PathBuf, Option<Stamp>)> = self.stamps.iter().map(|(p, s)| (p.clone(), *s)).collect();
        self.looking += 1;
        let job = cx.background_executor().spawn(async move { all.into_iter().filter(|(p, s)| fresh::stamp(p) != *s).map(|x| x.0).collect::<Vec<_>>() });
        cx.spawn_in(window, async move |this, cx| {
            let v = job.await;
            let _ = this.update_in(cx, |m, w, cx| {
                m.looking -= 1;
                for p in v {
                    m.stamps.remove(&p);
                    m.pics.remove(&p);
                }
                m.refresh(w, cx);
            });
        })
        .detach();
    }

    fn find_places(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.place_round += 1;
        self.looking += 1;
        let round = self.place_round;
        let to: Vec<PathBuf> = self.plan.jobs.iter().map(|j| self.plan.target(j, &self.ends)).collect();
        // What is known of a name stays until more is known, or the window would flicker with every letter.
        self.places.resize_with(to.len(), Default::default);
        let job = cx.background_executor().spawn(async move {
            to.into_iter().map(|p| {
                let (dir, there) = (p.parent().is_some_and(Path::is_dir), clio_files::win::exists(&p));
                let other = if there { fresh::numbered(&p) } else { p.clone() };
                let there = there.then(|| fresh::stamp(&p).unwrap_or((0, None)));
                (p, Place { dir, there, other })
            }).collect::<Vec<_>>()
        });
        cx.spawn_in(window, async move |this, cx| {
            let v = job.await;
            let _ = this.update_in(cx, |m, w, cx| {
                m.looking -= 1;
                if m.place_round == round {
                    m.places = v;
                    m.judge(w, cx);
                }
            });
        })
        .detach();
    }

    /// What is known about the place of a new file, if that is still the file.
    fn place(&self, n: usize) -> Option<&Place> {
        let to = self.plan.target(self.plan.jobs.get(n)?, &self.ends);
        self.places.get(n).filter(|p| p.0 == to).map(|p| &p.1)
    }

    /// What can be made and what is wrong, and what will come out.
    fn judge(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let (plan, many) = (&self.plan, self.plan.many());
        self.states = plan.jobs.iter().enumerate().map(|(n, j)| plan.state(j, &self.pics, &self.ends, self.place(n))).collect();
        let mut lines: Vec<String> = self.said.iter().cloned().collect();
        for (n, j) in plan.jobs.iter().enumerate().filter(|(_, j)| j.on || !many) {
            let of = |t: &str| if many { fill(words::PACK_OF_SET, &[&j.name, &t]) } else { t.to_string() };
            lines.extend(self.failed.get(&n).map(|t| of(t)));
            let wrongs = plan.wrongs(j, &self.pics, &self.ends, self.place(n));
            match &self.states[n] {
                State::Bad(t) if many && wrongs.is_empty() => lines.push(of(t)),
                _ => {}
            }
            lines.extend(wrongs.iter().map(|w| of(&if many && w.row.is_some() { w.long.replacen('：', " の", 1) } else { w.long.clone() })));
        }
        self.errors.update(cx, |e, cx| e.set(lines.join("\n"), cx));
        self.draw_sketch(window, cx);
        cx.notify();
    }

    fn draw_sketch(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let new = self.plan.sketch(self.plan.job(), &self.pics, &self.ends);
        let key: Option<Key> = new.as_ref().map(|(v, size)| (v.iter().map(|s| match s {
            Slot::Value(v) => (0, None, false, v.to_bits()),
            Slot::From { of, take, invert } => (Arc::as_ptr(of) as usize, Some(*take), *invert, 0),
        }).collect(), *size));
        if key == self.sketch {
            return;
        }
        self.sketch = key;
        self.sketch_round += 1;
        let Some((slots, to)) = new else {
            self.pixels = None;
            return self.show_sketch();
        };
        let round = self.sketch_round;
        let job = cx.background_executor().spawn(async move {
            let v: Vec<Slot<&Small>> = slots.iter().map(|s| match s {
                Slot::Value(v) => Slot::Value(*v),
                Slot::From { of, take, invert } => Slot::From { of: of.as_ref(), take: *take, invert: *invert },
            }).collect();
            preview(&v, to, KEPT)
        });
        cx.spawn_in(window, async move |this, cx| {
            let r = job.await;
            let _ = this.update(cx, |m, cx| {
                if m.sketch_round == round {
                    m.pixels = r.ok();
                    m.show_sketch();
                    cx.notify();
                }
            });
        })
        .detach();
    }

    /// The picture in the way in which it is looked at.
    fn show_sketch(&mut self) {
        self.gone.extend(self.picture.take());
        let Some(((w, h), px)) = &self.pixels else { return };
        // Blue first, as GPUI wants it.
        let view = self.view.filter(|v| *v < self.plan.job().used());
        let v: Vec<u8> = px.iter().flat_map(|p| match view {
            None => [p[2], p[1], p[0], 255],
            Some(n) => [p[n], p[n], p[n], 255],
        }).collect();
        self.picture = image::RgbaImage::from_raw(*w, *h, v).map(|i| Arc::new(RenderImage::new(smallvec::smallvec![image::Frame::new(i)])));
    }

    // ---- pictures come and go ----

    /// The folder that the main window shows by now: pictures from elsewhere are saved there.
    fn here(&self, cx: &App) -> Option<PathBuf> {
        self.main.read_with(cx, |m, _| m.open.as_ref().map(|o| o.project.abs(&m.tabs.cur().p.folder))).ok().flatten()
    }

    fn row_at(&self, at: Point<Pixels>) -> Option<usize> {
        self.bounds.get().iter().position(|b| b.contains(&at))
    }

    fn aim(&self, paths: &[PathBuf], at: Point<Pixels>) -> Option<Over> {
        match paths.iter().filter(|p| pack::is_picture(p)).count() {
            0 => None,
            1 => Some(self.row_at(at).map_or(Over::All, Over::Row)),
            _ => Some(Over::All),
        }
    }

    pub(super) fn drop_files(&mut self, paths: &[PathBuf], at: Point<Pixels>, window: &mut Window, cx: &mut Context<Self>) {
        self.over = None;
        let to = self.aim(paths, at);
        self.take_in(paths.to_vec(), if let Some(Over::Row(n)) = to { Some(n) } else { None }, window, cx);
    }

    fn take_in(&mut self, paths: Vec<PathBuf>, row: Option<usize>, window: &mut Window, cx: &mut Context<Self>) {
        let (mut all, other): (Vec<_>, Vec<_>) = paths.into_iter().partition(|p| pack::is_picture(p));
        let here = self.here(cx);
        if !all.is_empty() {
            self.change(None, window, cx, |p, e| {
                p.here = here.unwrap_or(p.here.clone());
                match row.filter(|_| all.len() == 1) {
                    Some(n) => p.put(n, all.remove(0), e),
                    None => p.sort(all, e),
                }
            });
        }
        if let Some(p) = other.first().filter(|_| self.saving.is_none()) {
            self.said = Some(fill(words::PACK_NOT_PICTURE, &[&pack::file_name(p)]));
            self.judge(window, cx);
        }
        cx.notify();
    }

    fn drop_held(&mut self, from: From, at: Point<Pixels>, window: &mut Window, cx: &mut Context<Self>) {
        self.over = None;
        cx.notify();
        let Some(n) = self.row_at(at) else { return };
        match from {
            From::Row(o) if o != n => self.change(None, window, cx, |p, _| p.swap(o, n)),
            From::Row(_) => {}
            From::Idle(i) => self.change(None, window, cx, |p, e| {
                if let Some(x) = p.job().idle.get(i).map(|x| x.0.clone()) {
                    p.put(n, x, e);
                }
            }),
        }
    }

    fn browse(&mut self, n: usize, window: &mut Window, cx: &mut Context<Self>) {
        let hwnd = self.hwnd;
        let job = cx.background_executor().spawn(async move { win::pick_files(hwnd, words::PACK_BROWSE, Some((words::PICTURE_LIST, "*.png;*.tga;*.tif;*.tiff;*.jpg;*.jpeg;*.exr;*.hdr"))) });
        cx.spawn_in(window, async move |this, cx| {
            let v = job.await;
            if !v.is_empty() {
                let _ = this.update_in(cx, |m, w, cx| m.take_in(v, Some(n), w, cx));
            }
        })
        .detach();
    }

    fn pick_place(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let (hwnd, at) = (self.hwnd, self.plan.dir(self.plan.job()));
        let job = cx.background_executor().spawn(async move { win::pick_folder(hwnd, words::PACK_PICK_PLACE, &at) });
        cx.spawn_in(window, async move |this, cx| {
            if let Some(d) = job.await {
                let _ = this.update_in(cx, |m, w, cx| m.change(None, w, cx, |p, _| p.job_mut().dir = Some(d)));
            }
        })
        .detach();
    }

    // ---- saving ----

    /// What will be made: of several only those with a tick that can be.
    fn ready(&self) -> Vec<usize> {
        let many = self.plan.many();
        (0..self.plan.jobs.len()).filter(|n| (self.plan.jobs[*n].on || !many) && matches!(self.states.get(*n), Some(State::Good | State::Lacks(_)))).collect()
    }

    pub(super) fn can_save(&self) -> bool {
        self.saving.is_none() && !self.ready().is_empty() && !self.plan.jobs.iter().zip(&self.states).any(|(j, s)| j.on && *s == State::Waiting)
    }

    /// The file that goes to the recycle bin for this one.
    fn replaces(&self, n: usize) -> Option<Stamp> {
        let j = &self.plan.jobs[n];
        self.place(n).and_then(|p| p.there).filter(|_| j.replace && !self.plan.is_own(&self.plan.target(j, &self.ends)))
    }

    /// `sure`: the user has said that files may be replaced.
    pub(super) fn save(&mut self, sure: bool, window: &mut Window, cx: &mut Context<Self>) {
        cx.notify();
        self.ask = None;
        if !self.can_save() {
            return;
        }
        let ready = self.ready();
        if !sure && ready.iter().any(|n| self.replaces(*n).is_some()) {
            self.ask = Some(Ask::Replace);
            return window.focus(&self.focus, cx);
        }
        let v: Vec<Work> = ready.iter().filter_map(|n| {
            let j = &self.plan.jobs[*n];
            Some(Work { job: *n, name: j.name.clone(), recipe: self.plan.recipe(j, &self.pics, &self.ends)?, to: self.plan.target(j, &self.ends), replace: self.replaces(*n) })
        }).collect();
        let stop = Arc::new(AtomicBool::new(false));
        self.saving = Some(Saving { stop: stop.clone(), done: 0, total: v.len(), name: v.first().map_or(String::new(), |w| w.name.clone()), since: std::time::Instant::now(), closing: false });
        self.busy.set(true);
        self.failed.clear();
        self.said = None;
        self.judge(window, cx);
        let (tx, mut rx) = unbounded();
        // One after the other: each uses all there is of the machine, and no more memory than it needs alone.
        cx.background_executor().spawn(async move {
            for (k, w) in v.iter().enumerate() {
                if stop.load(Ordering::Relaxed) {
                    break;
                }
                let _ = tx.unbounded_send(News::Begun(k, w.name.clone()));
                let t = std::time::Instant::now();
                let r = work(w, &stop);
                log(|| format!("pack: {} in {} ms: {r:?}", w.to.display(), t.elapsed().as_millis()));
                let _ = tx.unbounded_send(News::Over(w.job, r));
            }
        }).detach();
        cx.spawn_in(window, async move |this, cx| {
            cx.background_executor().timer(SHOW_AFTER).await;
            let _ = this.update(cx, |_, cx| cx.notify());
        })
        .detach();
        cx.spawn_in(window, async move |this, cx| {
            let mut made = vec![];
            while let Some(n) = rx.next().await {
                let _ = this.update(cx, |m, cx| {
                    match n {
                        News::Begun(k, name) => if let Some(s) = &mut m.saving {
                            (s.done, s.name) = (k, name);
                        },
                        News::Over(_, Ok(p)) => made.push(p),
                        News::Over(n, Err(e)) => if !e.is_empty() {
                            m.failed.insert(n, e);
                        },
                    }
                    cx.notify();
                });
            }
            let _ = this.update_in(cx, |m, window, cx| m.saved(made, window, cx));
        })
        .detach();
    }

    fn saved(&mut self, made: Vec<PathBuf>, window: &mut Window, cx: &mut Context<Self>) {
        let Some(s) = self.saving.take() else { return };
        self.busy.set(false);
        let n = made.len();
        let note = match (&made[..], self.failed.len()) {
            _ if s.stop.load(Ordering::Relaxed) => Some(fill(words::PACK_STOPPED, &[&n])),
            ([], _) => None,
            ([p], 0) => Some(fill(words::PACK_SAVED, &[&pack::file_name(p)])),
            (_, 0) => Some(fill(words::PACK_SAVED_MANY, &[&n])),
            (_, bad) => Some(fill(words::PACK_SAVED_SOME, &[&n, &bad])),
        };
        let (main, home) = (self.main.clone(), self.home);
        // Said there, as that is where the new files come up.
        cx.defer(move |cx| {
            let _ = home.update(cx, |_, window, cx| main.update(cx, |m, cx| if let Some(n) = note { m.pack_done(n, window, cx) } else { m.quit_if_done(window) }));
        });
        if s.closing {
            return window.remove_window();
        }
        if self.ask == Some(Ask::Close) {
            self.ask = None;
        }
        self.look_again(window, cx);
        self.refresh(window, cx);
    }

    /// Whether the window may go now. While something is made, that is for the user to say.
    pub(super) fn hwnd(&self) -> isize {
        self.hwnd
    }

    fn may_close(&mut self, cx: &mut Context<Self>) -> bool {
        if self.saving.is_some() {
            self.ask = Some(Ask::Close);
            cx.notify();
        }
        self.saving.is_none()
    }

    fn stop_and_close(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.ask = None;
        match &mut self.saving {
            Some(s) => {
                s.closing = true;
                s.stop.store(true, Ordering::Relaxed);
            }
            None => window.remove_window(),
        }
        cx.notify();
    }

    fn key(&mut self, e: &KeyDownEvent, window: &mut Window, cx: &mut Context<Self>) {
        let (k, m) = (e.keystroke.key.as_str(), &e.keystroke.modifiers);
        let inputs = || [&self.name, &self.end].into_iter().chain(&self.values);
        let (typing, composing) = (inputs().any(|i| i.read(cx).focus.is_focused(window)), inputs().any(|i| i.read(cx).composing()));
        if composing {
            return;
        }
        if let Some(a) = self.ask {
            match k {
                "escape" => self.ask = None,
                "enter" if a == Ask::Replace && !e.is_held => self.save(true, window, cx),
                _ => return,
            }
            cx.stop_propagation();
            return cx.notify();
        }
        match k {
            "s" if m.control => if !e.is_held {
                self.save(false, window, cx)
            },
            "z" if m.control && !m.shift => self.take_back(window, cx),
            "tab" => if m.shift { window.focus_prev(cx) } else { window.focus_next(cx) },
            "enter" if typing => window.focus(&self.focus, cx),
            "delete" if !typing => if let Some(n) = self.row {
                self.change(None, window, cx, |p, _| p.clear(n))
            },
            "escape" if self.menu.take().is_some() => cx.notify(),
            "escape" if typing => window.focus(&self.focus, cx),
            "escape" => if self.may_close(cx) {
                window.remove_window()
            },
            _ => return,
        }
        cx.stop_propagation();
    }

    // ---- drawing ----

    fn list(&self, m: Menu, width: f32, rows: impl FnOnce(&mut Context<Self>) -> Vec<Stateful<Div>>, cx: &mut Context<Self>) -> Option<Div> {
        let t = th();
        (self.menu == Some(m)).then(|| {
            let rows = rows(cx);
            let list = div().id("pack-list").occlude().w(s(width)).max_h(s(320.0)).overflow_y_scroll().py(s(4.0)).bg(rgb(t.raised)).border_1().border_color(rgb(t.raised_edge)).rounded(s(t.r_band)).shadow_lg().text_color(rgb(t.item))
                .on_mouse_down_out(cx.listener(move |x, _, _, cx| {
                    // The click may be on the same button, which is not to open it again.
                    if x.menu == Some(m) {
                        (x.menu, x.menu_shut) = (None, Some(m));
                        cx.notify();
                    }
                }))
                .children(rows);
            div().absolute().top(s(26.0)).left_0().child(deferred(anchored().anchor(Anchor::TopLeft).snap_to_window_with_margin(px(6.0)).child(list)).with_priority(1))
        })
    }

    fn opener(&self, id: &'static str, m: Menu, word: String, cx: &mut Context<Self>) -> Stateful<Div> {
        way(button(id, "")).debug_selector(move || id.into()).w_full()
            .child(text(word).flex_1().min_w_0().pr(s(6.0))).child(div().flex_none().quiet(th().dim).child("▾"))
            .on_click(cx.listener(move |x, _, _, cx| {
                let shut = x.menu_shut.take() == Some(m);
                x.menu = (!shut && x.menu != Some(m) && x.saving.is_none()).then_some(m);
                cx.notify();
            }))
    }

    fn label(&self, t: &'static str) -> Div {
        div().flex_none().min_w(s(32.0)).text_size(s(th().size_small)).quiet(th().dim).child(t)
    }

    fn boxed(&self, i: &Entity<input::TextInput>, window: &Window, cx: &App) -> Div {
        let t = th();
        let on = i.read(cx).focus.is_focused(window);
        div().h(s(26.0)).px(s(6.0)).rounded(s(t.r_button)).bg(rgb(t.field)).border_1().border_color(rgb(if on { t.focus } else { t.raised_edge })).child(i.clone())
    }

    fn kind_line(&self, window: &Window, cx: &mut Context<Self>) -> Div {
        let now = self.plan.kind.clone();
        let list = self.list(Menu::Kind, 360.0, |cx| {
            let all = pack::kinds(&self.ends).into_iter().map(Some).chain([None]);
            all.enumerate().map(|(n, k)| choice(("kind", n), pack::title(k.as_ref()), k == now).debug_selector(move || format!("kind-{n}")).on_click(cx.listener(move |m, _, w, cx| {
                m.menu = None;
                let k = k.clone();
                if k != m.plan.kind {
                    m.change(None, w, cx, |p, e| p.choose(k, e));
                }
                cx.notify();
            }))).collect()
        }, cx);
        let free = self.plan.kind.is_none().then(|| div().flex().items_center().gap(s(6.0)).child(self.label(words::PACK_END_LABEL)).child(self.boxed(&self.end, window, cx).w(s(120.0)).debug_selector(|| "pack-end".into())));
        div().flex_none().flex().flex_wrap().items_center().gap(s(8.0)).child(self.label(words::PACK_TYPE))
            .child(div().relative().flex_1().min_w(s(200.0)).max_w(s(360.0)).child(self.opener("pack-kind", Menu::Kind, pack::title(self.plan.kind.as_ref()), cx)).children(list)).children(free)
            .child(div().id("pack-help").flex_none().ml_auto().size(s(16.0)).flex().items_center().justify_center().rounded(s(8.0)).border_1().border_color(rgb(th().help)).text_color(rgb(th().help)).text_size(s(th().size_small)).line_height(s(14.0)).child("?").tooltip(tip(words::PACK_HELP.join("\n"))))
    }

    fn row(&self, n: usize, two: bool, window: &Window, cx: &mut Context<Self>) -> Div {
        let t = th();
        let (job, r) = (self.plan.job(), &self.plan.job().rows[n]);
        let unused = n == 3 && !job.alpha;
        let pic = r.pic.as_ref().filter(|_| !unused);
        let info = pic.and_then(|p| if let Some(Pic::Ready(i)) = self.pics.get(p) { Some(i.clone()) } else { None });
        let taken = if pic.is_some() { r.taken(&self.pics, &self.ends) } else { None };
        let wrongs: Vec<_> = self.plan.wrongs(job, &self.pics, &self.ends, None).into_iter().filter(|w| w.row == Some(n)).collect();
        let dragged = cx.has_active_drag();
        let over = dragged && self.over == Some(Over::Row(n)) && self.held != Some(n);
        let other = dragged && self.held == Some(n) && matches!(self.over, Some(Over::Row(o)) if o != n);
        let letter = div().flex_none().w(s(12.0)).font_weight(FontWeight::BOLD).text_color(rgb([0xe0605c, 0x4fae55, 0x5a93e6, t.item][n])).child(LETTERS[n]);
        let letter = div().flex_none().w(s(36.0)).flex().items_center().gap(s(4.0)).child(if n == 3 {
            div().id("use-a").debug_selector(|| "use-a".into()).flex_none().cursor_pointer().tooltip(tip(words::PACK_USE_A)).child(super::dialog::tick_box(job.alpha))
                .on_click(cx.listener(|m, _, w, cx| m.change(None, w, cx, |p, _| p.job_mut().alpha = !p.job().alpha)))
        } else {
            div().id(("pad", n)).flex_none().w(s(16.0))
        }).child(letter);
        let holds = if self.plan.kind.is_none() && !unused {
            let now = r.holds;
            let list = self.list(Menu::Holds(n), 130.0, |cx| Holds::ALL.into_iter().filter(|h| !h.is_color()).enumerate().map(|(i, h)| choice(("holds", i), h.name(), h == now).debug_selector(move || format!("holds-{}", h.name())).on_click(cx.listener(move |m, _, w, cx| {
                m.menu = None;
                m.change(None, w, cx, |p, _| p.hold(n, h));
            }))).collect(), cx);
            div().relative().child(self.opener(["holds-r", "holds-g", "holds-b", "holds-a"][n], Menu::Holds(n), now.name().into(), cx)).children(list)
        } else {
            let k = self.plan.kind.as_ref().is_some_and(|k| k.inverted[n]);
            div().child(text(pack::holds_text(r.holds, k)).text_color(rgb(t.item)))
        }.flex_none().w(s(92.0));
        let small = |x: String, c: u32| text(x).text_size(s(t.size_small)).text_color(rgb(c));
        let inside: Vec<AnyElement> = if let Some(p) = pic {
            let name = pack::file_name(p);
            let bad = matches!(self.pics.get(p), Some(Pic::Failed(_)));
            // Long names lose their middle: what is in the picture is said at the end.
            let cut = name.char_indices().rev().take(14).last().map_or(0, |c| c.0);
            let (head, tail) = if name.chars().count() > 16 { name.split_at(cut) } else { (name.as_str(), "") };
            let note = match wrongs.first().filter(|w| !w.short.is_empty()) {
                Some(w) if w.short == words::PACK_TAKE_ROW => Some(small(w.short.clone(), t.warn)),
                Some(w) => Some(small(w.short.clone(), t.bad)),
                None if matches!(self.pics.get(p), Some(Pic::Waiting) | None) => Some(small(words::PACK_LOADING.into(), t.faint)),
                None if info.as_ref().is_some_and(|i| i.cut) => Some(small(words::PACK_CUT.into(), t.warn)),
                None => None,
            };
            let note = if over { Some(small(words::PACK_SWAP.into(), t.accent)) } else { note };
            vec![div().flex_1().min_w_0().flex().flex_col().justify_center()
                .child(div().flex().min_w_0().line_height(s(17.0)).text_color(rgb(t.text)).children(bad.then(|| div().flex_none().pr(s(4.0)).text_color(rgb(t.bad)).child("⚠"))).child(text(head.to_string()).min_w_0()).child(div().flex_none().child(tail.to_string())))
                .children(note.map(|d| d.line_height(s(14.0)))).into_any_element()]
        } else {
            let value = div().flex_none().flex().items_center().gap(s(4.0)).text_size(s(t.size_small)).child(div().quiet(t.dim).child(words::PACK_VALUE_LABEL))
                .child(self.boxed(&self.values[n], window, cx).w(s(52.0)).h(s(24.0)).debug_selector(move || format!("value-{n}")).when(!wrongs.is_empty(), |d| d.border_color(rgb(t.bad))));
            vec![text(if unused { words::PACK_UNUSED } else { words::PACK_DROP }).flex_1().min_w_0().quiet(t.faint).into_any_element(), if unused { div().into_any_element() } else { value.into_any_element() }]
        };
        let facts = pic.map(|p| {
            let path = p.display().to_string();
            info.as_ref().map_or(path.clone(), |i| format!("{path}\n{}", fill(words::PACK_FACTS, &[&i.size.0, &i.size.1, &i.bits])))
        });
        let picked = self.row == Some(n) && pic.is_some();
        let bounds = self.bounds.clone();
        let field = div().id(("pack-field", n)).debug_selector(move || format!("pack-field-{n}")).flex_1().min_w_0().h(s(38.0)).px(s(8.0)).flex().items_center().gap(s(6.0)).rounded(s(t.r_button)).border_1()
            .when(pic.is_none(), |d| d.border_dashed()).when(pic.is_some(), |d| d.bg(rgb(t.field)))
            .border_color(rgb(if over || other || picked { t.accent } else { t.raised_edge })).children(inside)
            .when_some(facts, |d, f| d.tooltip(tip(f)))
            .on_click(cx.listener(move |m, _, w, cx| {
                m.row = Some(n);
                w.focus(&m.focus, cx);
                cx.notify();
            }))
            .when_some(pic.map(|p| pack::file_name(p)), |d, name| d.cursor_grab().on_drag(Held { from: From::Row(n), name }, |h, _, _, cx| cx.new(|_| Ghost(h.name.clone()))));
        let off = pic.is_none();
        let takes = joined(Take::ALL.into_iter().enumerate().map(|(i, k)| {
            let none = off || k == Take::A && info.as_ref().is_some_and(|i| !i.alpha);
            let (d, on) = segment(("take", n * 8 + i), if k == Take::Bright { words::BRIGHT } else { LETTERS[i] }, taken == Some(k), none);
            let d = d.debug_selector(move || format!("take-{n}-{i}")).px(s(7.0));
            (if off { d } else if none { d.tooltip(tip(words::PACK_NO_A)) } else { way(d).tooltip(tip(words::PACK_TAKES)).on_click(cx.listener(move |m, _, w, cx| m.change(None, w, cx, |p, _| p.job_mut().rows[n].take = Some(k)))) }, on)
        }).collect());
        let missing = info.is_some() && taken.is_none();
        let takes = div().flex_none().rounded(s(t.r_button + 1.0)).border_1().border_color(if missing { rgb(t.warn) } else { rgba(0) }).when(off, |d| d.opacity(0.4)).child(takes);
        let invert = check(("invert", n), words::INVERT, r.invert && !off).debug_selector(move || format!("invert-{n}")).flex_none().when(off, |d| d.opacity(0.4));
        let invert = if off { invert } else { invert.on_click(cx.listener(move |m, _, w, cx| m.change(None, w, cx, |p, _| p.job_mut().rows[n].invert ^= true))) };
        let browse = way(button(("browse", n), "…").tooltip(tip(words::PACK_BROWSE)).on_click(cx.listener(move |m, _, w, cx| if m.saving.is_none() { m.browse(n, w, cx) })));
        let out = icon_button(("out", n), "close", if off { "" } else { words::PACK_OUT }, false).debug_selector(move || format!("out-{n}")).when(off, |d| d.opacity(0.3));
        let out = if off { out } else { way(out).on_click(cx.listener(move |m, _, w, cx| m.change(None, w, cx, |p, _| p.clear(n)))) };
        let first = div().flex().items_center().gap(s(6.0)).child(letter).child(holds).child(field).child(browse);
        let all = if two {
            div().flex().flex_col().gap(s(4.0)).child(first.child(out)).child(div().flex().items_center().gap(s(8.0)).pl(s(42.0)).child(takes).child(invert))
        } else {
            first.child(takes).child(invert).child(out)
        };
        all.relative().flex_none().p(s(2.0)).rounded(s(t.r_button)).border_1().border_color(if over || other { rgb(t.accent) } else { rgba(0) }).when(unused && !over, |d| d.opacity(0.6))
            .child(canvas(move |b, _, _| { let mut v = bounds.get(); v[n] = b; bounds.set(v) }, |_, _, _, _| {}).absolute().top_0().left_0().size_full())
    }

    fn idle(&self, cx: &mut Context<Self>) -> Option<Div> {
        let (t, v) = (th(), &self.plan.job().idle);
        (!v.is_empty()).then(|| div().flex_none().flex().flex_col().gap(s(4.0)).child(say(words::PACK_IDLE)).child(div().flex().flex_wrap().gap(s(6.0)).children(v.iter().enumerate().map(|(i, (p, why))| {
            let name = pack::file_name(p);
            let why: Idle = *why;
            div().id(("idle", i)).debug_selector(move || format!("idle-{i}")).max_w_full().h(s(26.0)).pl(s(8.0)).pr(s(1.0)).flex().items_center().gap(s(6.0)).rounded(s(t.r_button)).bg(rgb(t.raised)).border_1().border_color(rgb(t.raised_edge)).cursor_grab()
                .tooltip(tip(p.display().to_string())).child(text(name.clone()).min_w_0().text_color(rgb(t.item))).child(div().flex_none().text_size(s(t.size_small)).quiet(t.dim).child(why.say()))
                .child(icon_button(("idle-out", i), "close", "", false).debug_selector(move || format!("idle-out-{i}")).size(s(22.0)).on_click(cx.listener(move |m, _, w, cx| m.change(None, w, cx, |p, _| drop(p.job_mut().idle.remove(i))))))
                .on_drag(Held { from: From::Idle(i), name }, |h, _, _, cx| cx.new(|_| Ghost(h.name.clone())))
        }))))
    }

    fn output(&self, window: &Window, cx: &mut Context<Self>) -> Div {
        let (t, p, job) = (th(), &self.plan, self.plan.job());
        let (to, place) = (p.target(job, &self.ends), self.place(p.at));
        let dir = p.dir(job);
        let shown = match dir.strip_prefix(&p.root) {
            Ok(r) => format!("/{}", r.to_string_lossy().replace('\\', "/")),
            Err(_) => dir.display().to_string(),
        };
        let line = || div().flex_none().flex().flex_wrap().items_center().gap(s(8.0));
        let name = div().flex_1().min_w(s(200.0)).flex().items_center().gap(s(6.0)).child(self.label(words::PACK_FILE)).child(self.boxed(&self.name, window, cx).flex_1().min_w_0().debug_selector(|| "pack-name".into())).child(div().flex_none().quiet(t.dim).child(format!(".{}", p.ext())));
        let at = div().flex_1().min_w(s(200.0)).flex().items_center().gap(s(6.0)).child(self.label(words::PACK_PLACE))
            .child(div().id("pack-dir").flex_1().min_w_0().h(s(26.0)).px(s(6.0)).flex().items_center().rounded(s(t.r_button)).border_1().border_color(rgb(t.raised_edge)).text_color(rgb(t.item)).tooltip(tip(dir.display().to_string())).child(text(shown).min_w_0()))
            .child(way(button("pack-place", "…").tooltip(tip(words::PACK_PICK_PLACE)).on_click(cx.listener(|m, _, w, cx| if m.saving.is_none() { m.pick_place(w, cx) }))));
        let own = p.is_own(&to);
        let there = place.filter(|x| x.there.is_some() && job.leader_known()).map(|x| {
            let way_of = |id: &'static str, word, on: bool, replace: bool, off: bool, cx: &mut Context<Self>| {
                let (d, on) = segment(id, word, on, off);
                let d = d.debug_selector(move || id.into());
                (if off { d.tooltip(tip(words::PACK_IS_OWN)) } else { way(d).on_click(cx.listener(move |m, _, w, cx| m.change(None, w, cx, |p, _| p.job_mut().replace = replace))) }, on)
            };
            let replace = job.replace && !own;
            line().pl(s(38.0)).text_size(s(t.size_small)).child(div().flex_none().text_color(rgb(t.warn)).child(words::PACK_THERE))
                .child(joined(vec![way_of("pack-number", words::PACK_NUMBER, !replace, false, false, cx), way_of("pack-replace", words::PACK_REPLACE, replace, true, own, cx)]))
                .children((!replace).then(|| text(pack::file_name(&x.other)).min_w_0().quiet(t.dim)))
        });
        let pair = |ids: [&'static str; 2], words: [&'static str; 2], second: bool, off: bool, set: fn(&mut Plan, bool), cx: &mut Context<Self>| {
            joined([0, 1].map(|i| {
                let off = off && i == 1;
                let (d, on) = segment(ids[i], words[i], second == (i == 1), off);
                let d = d.debug_selector(move || ids[i].into());
                (if off { d } else { way(d).on_click(cx.listener(move |m, _, w, cx| m.change(None, w, cx, |p, _| set(p, i == 1)))) }, on)
            }).into()).flex_none()
        };
        let size = |n: Option<u32>| {
            let mut q = p.clone();
            q.long = n;
            let real = q.size(job, &self.pics).map(|(w, h)| format!("{w}×{h}"));
            match n {
                None => fill(words::PACK_LARGEST, &[&real.unwrap_or_default()]),
                Some(n) => real.unwrap_or(n.to_string()),
            }.trim().to_string()
        };
        let sizes = self.list(Menu::Size, 250.0, |cx| [None].into_iter().chain(SIZES.map(Some)).enumerate().map(|(i, n)| choice(("size", i), size(n), n == p.long).debug_selector(move || format!("size-{i}")).on_click(cx.listener(move |m, _, w, cx| {
            m.menu = None;
            m.change(None, w, cx, |p, _| p.long = n);
        }))).collect(), cx);
        let bits = pair(["bits-8", "bits-16"], ["8bit", "16bit"], p.is_deep(), p.tga, |p, v| p.deep = v, cx);
        div().flex_none().flex().flex_col().gap(s(6.0)).child(line().child(name).child(at)).children(there).child(
            line().child(pair(["pack-png", "pack-tga"], ["PNG", "TGA"], p.tga, false, |p, v| p.tga = v, cx)).child(bits).children(p.loses(job, &self.pics).then(|| div().flex_none().text_size(s(t.size_small)).text_color(rgb(t.warn)).child(words::PACK_WAS_16)))
                .child(div().flex_1().min_w(s(240.0)).flex().items_center().gap(s(6.0)).child(self.label(words::PACK_SIZE)).child(div().relative().flex_1().min_w_0().max_w(s(260.0)).child(self.opener("pack-size", Menu::Size, size(p.long), cx)).children(sizes))),
        )
    }

    fn result(&self, cx: &mut Context<Self>) -> Div {
        let (t, used) = (th(), self.plan.job().used());
        let now = self.view.filter(|v| *v < used);
        let tabs = joined([None, Some(0), Some(1), Some(2), Some(3)].into_iter().map(|v| {
            let (i, off) = (v.map_or(0, |v| v + 1), v.is_some_and(|v| v >= used));
            let (d, on) = segment(("look", i), v.map_or(words::RGB, |v| LETTERS[v]), v == now, off);
            let d = d.debug_selector(move || format!("look-{i}"));
            (if off { d } else { way(d).on_click(cx.listener(move |m, _, _, cx| {
                m.view = v;
                m.show_sketch();
                cx.notify();
            })) }, on)
        }).collect());
        div().flex_1().min_w_0().min_h(s(190.0)).flex().flex_col().gap(s(6.0)).child(div().flex_none().flex().child(tabs))
            .child(div().flex_1().min_h(s(160.0)).relative().rounded(s(t.r_button)).overflow_hidden().bg(rgb(t.quick)).border_1().border_color(rgb(t.edge)).children(self.picture.clone().map(|i| img(i).absolute().top_0().left_0().w(relative(1.0)).h_full().object_fit(ObjectFit::Contain))))
    }

    fn sets(&self, width: f32, cx: &mut Context<Self>) -> Div {
        let t = th();
        let state = |n: usize| self.failed.get(&n).map(|e| State::Bad(e.clone())).or_else(|| self.states.get(n).cloned()).unwrap_or(State::Waiting);
        let bad = (0..self.plan.jobs.len()).filter(|n| matches!(state(*n), State::Bad(_))).count();
        let only = self.only_bad && bad > 0;
        let rows = self.plan.jobs.iter().enumerate().filter(|(n, _)| !only || matches!(state(*n), State::Bad(_))).map(|(n, j)| {
            let (note, color) = match state(n) {
                State::Good => (None, t.dim),
                State::Lacks(w) => (Some(w), t.warn),
                State::Bad(w) => (Some(w), t.bad),
                State::Waiting => (Some(words::PACK_LOADING.into()), t.faint),
            };
            let on = n == self.plan.at;
            let whole = note.as_ref().map_or(j.name.clone(), |w| format!("{}\n{w}", j.name));
            div().id(("set", n)).debug_selector(move || format!("set-{n}")).flex_none().min_h(s(36.0)).px(s(8.0)).flex().items_center().gap(s(8.0)).cursor_pointer().tooltip(tip(whole)).rounded(s(t.r_button)).when(on, |d| d.bg(rgb(t.selected))).when(!on, |d| d.group(LIT).hover(|x| x.bg(rgb(t.hover))))
                .child(div().id(("tick", n)).debug_selector(move || format!("tick-{n}")).flex_none().child(super::dialog::tick_box(j.on)).on_click(cx.listener(move |m, _, w, cx| {
                    cx.stop_propagation();
                    m.change(None, w, cx, |p, _| p.jobs[n].on ^= true)
                })))
                .child(div().flex_1().min_w_0().child(text(j.name.clone()).text_color(rgb(if on { t.strong } else { t.item }))).children(note.map(|w| text(w).text_size(s(t.size_small)).text_color(rgb(color)))))
                .on_click(cx.listener(move |m, _, w, cx| {
                    (m.plan.at, m.row, m.menu) = (n, None, None);
                    m.refresh(w, cx);
                }))
        }).collect::<Vec<_>>();
        let filter = (bad > 0).then(|| super::panel::lit(button("only-bad", fill(words::PACK_BAD, &[&bad])), only).debug_selector(|| "only-bad".into()).mx(s(6.0)).mb(s(4.0)).on_click(cx.listener(|m, _, _, cx| {
            m.only_bad = !m.only_bad;
            cx.notify();
        })));
        div().flex_none().w(s(width)).h_full().flex().flex_col().py(s(6.0)).bg(t.sheer(t.side, 0.0)).border_r_1().border_color(rgb(t.edge)).children(filter.map(|f| div().flex_none().flex().child(f)))
            .child(div().id("sets").flex_1().min_h_0().overflow_y_scroll().px(s(4.0)).flex().flex_col().children(rows))
    }

    fn bottom(&self, cx: &mut Context<Self>) -> Div {
        let t = th();
        let told = self.saving.as_ref().filter(|x| x.total > 1 || x.since.elapsed() >= SHOW_AFTER);
        let bar = told.map(|x| {
            let part = x.done as f32 / x.total.max(1) as f32;
            let word = if x.stop.load(Ordering::Relaxed) { words::PACK_STOPPING.to_string() } else { fill(words::PACK_PROGRESS, &[&(x.done + 1).min(x.total), &x.total, &x.name]) };
            div().debug_selector(|| "pack-progress".into()).flex().flex_col().gap(s(4.0)).child(text(word).text_size(s(t.size_small)).text_color(rgb(t.item)))
                .child(div().w_full().h(s(3.0)).rounded(s(1.5)).bg(rgb(t.raised)).child(div().h_full().w(relative(part)).rounded(s(1.5)).bg(rgb(t.accent))))
        });
        let act = if told.is_some() {
            plain("pack-stop", words::PACK_STOP).debug_selector(|| "pack-stop".into()).on_click(cx.listener(|m, _, _, cx| {
                m.halt();
                cx.notify();
            }))
        } else {
            let ok = self.can_save();
            let b = strong("pack-save", if self.plan.many() { fill(words::PACK_SAVE_MANY, &[&self.ready().len()]) } else { words::PACK_SAVE.into() }).debug_selector(|| "pack-save".into());
            if ok { b.on_click(cx.listener(|m, _, w, cx| m.save(false, w, cx))) } else { b.opacity(0.4).cursor_default() }
        };
        div().flex_none().flex().flex_col().gap(s(8.0)).p(s(10.0)).border_t_1().border_color(rgb(t.edge)).children(bar)
            .child(div().flex().items_end().gap(s(10.0)).child(div().flex_1().min_w_0().child(self.errors.clone())).child(act.min_w(s(84.0)).justify_center()))
    }

    fn question(&self, cx: &mut Context<Self>) -> Option<Div> {
        let (t, a) = (th(), self.ask?);
        let no = |w, cx: &mut Context<Self>| plain("pack-no", w).debug_selector(|| "pack-no".into()).on_click(cx.listener(|m, _, _, cx| {
            m.ask = None;
            cx.notify();
        }));
        let (title, body, yes, no) = match a {
            Ask::Replace => {
                let v: Vec<usize> = self.ready().into_iter().filter(|n| self.replaces(*n).is_some()).collect();
                let body = if let [n] = v[..] { fill(words::PACK_REPLACE_ASK, &[&pack::file_name(&self.plan.target(&self.plan.jobs[n], &self.ends))]) } else { fill(words::PACK_REPLACE_MANY, &[&v.len()]) };
                (words::PACK_REPLACE_TITLE, body, strong("pack-yes", words::PACK_REPLACE).on_click(cx.listener(|m, _, w, cx| m.save(true, w, cx))), no(words::CANCEL, cx))
            }
            Ask::Close => (words::PACK_CLOSE_TITLE, words::PACK_CLOSE_ASK.into(), plain("pack-yes", words::PACK_CLOSE).on_click(cx.listener(|m, _, w, cx| m.stop_and_close(w, cx))), no(words::PACK_STAY, cx)),
        };
        let yes = yes.debug_selector(|| "pack-yes".into());
        Some(div().absolute().inset_0().occlude().bg(rgba(0x000000a0)).flex().items_center().justify_center().p(s(20.0)).child(
            div().w(s(420.0)).max_w_full().flex().flex_col().gap(s(12.0)).p(s(14.0)).bg(rgb(t.pane)).border_1().border_color(rgb(t.raised_edge)).rounded(s(t.r_panel)).shadow_lg()
                .child(div().font_weight(FontWeight::SEMIBOLD).text_color(rgb(t.strong)).child(title)).child(body).child(div().flex().flex_wrap().justify_end().gap(s(6.0)).child(no).child(yes)),
        ))
    }
}

impl Render for PackWindow {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        for i in self.gone.drain(..) {
            let _ = window.drop_image(i);
        }
        let t = th();
        let all = f32::from(window.viewport_size().width) / t.scale;
        let list = if all >= 760.0 { LIST } else { 150.0 };
        let wide = if self.plan.many() { all - list } else { all };
        let (beside, two) = (wide >= BESIDE, if wide >= BESIDE { wide / 2.0 < TWO_LINES } else { wide < TWO_LINES });
        let top = div().flex_none().h(s(32.0)).flex().items_center().bg(t.sheer(t.title, 0.18)).border_b_1().border_color(rgb(t.edge)).window_control_area(WindowControlArea::Drag)
            .child(div().flex_none().pl(s(12.0)).pr(s(8.0)).child(icon("pack", 16.0, t.logo))).child(text(words::PACK).flex_1().min_w_0().font_weight(FontWeight::SEMIBOLD).text_color(rgb(t.strong)))
            .child(window_button(if window.is_maximized() { "restore" } else { "maximize" }, WindowControlArea::Max, t.hover)).child(window_button("close", WindowControlArea::Close, t.close));
        let rows: Vec<Div> = (0..4).map(|n| self.row(n, two, window, cx)).collect();
        let controls = div().flex_none().flex().flex_col().gap(s(10.0)).child(self.kind_line(window, cx)).child(div().flex().flex_col().gap(s(if two { 6.0 } else { 2.0 })).children(rows)).children(self.idle(cx)).child(self.output(window, cx));
        let result = self.result(cx);
        let body = if beside {
            div().id("pack-body").flex_1().min_h_0().flex().gap(s(12.0)).p(s(10.0)).child(div().id("pack-left").flex_1().min_w_0().h_full().overflow_y_scroll().track_scroll(&self.scroll).child(controls)).child(result.h_full())
        } else {
            div().id("pack-body").flex_1().min_h_0().overflow_y_scroll().track_scroll(&self.scroll).flex().flex_col().gap(s(10.0)).p(s(10.0)).child(controls).child(result.w_full().flex_shrink_0())
        };
        let whole = self.over == Some(Over::All) && cx.has_active_drag();
        let sets = self.plan.many().then(|| self.sets(list, cx));
        div().size_full().relative().flex().flex_col().bg(rgb(t.window)).text_color(rgb(t.text)).text_size(s(t.size)).line_height(relative(1.4)).font(t.font.clone())
            .track_focus(&self.focus)
            .capture_any_mouse_down(cx.listener(|m, _, _, _| m.menu_shut = None))
            .on_key_down(cx.listener(|m, e, w, cx| m.key(e, w, cx)))
            .on_drag_move(cx.listener(|m, e: &DragMoveEvent<ExternalPaths>, _, cx| {
                m.held = None;
                let over = m.aim(e.drag(cx).paths(), e.event.position).filter(|_| m.saving.is_none() && m.ask.is_none());
                if m.over != over {
                    m.over = over;
                    cx.notify();
                }
            }))
            .on_drag_move(cx.listener(|m, e: &DragMoveEvent<Held>, _, cx| {
                let over = m.row_at(e.event.position).map(Over::Row).filter(|_| m.saving.is_none());
                let held = if let From::Row(n) = e.drag(cx).from { Some(n) } else { None };
                if (m.over, m.held) != (over, held) {
                    (m.over, m.held) = (over, held);
                    cx.notify();
                }
            }))
            .on_drop(cx.listener(|m, p: &ExternalPaths, w, cx| if m.ask.is_none() { m.drop_files(p.paths(), w.mouse_position(), w, cx) }))
            .on_drop(cx.listener(|m, h: &Held, w, cx| m.drop_held(h.from, w.mouse_position(), w, cx)))
            .child(top)
            .child(div().flex_1().min_h_0().flex().children(sets).child(div().flex_1().min_w_0().h_full().flex().flex_col().child(body).child(self.bottom(cx))))
            .children(whole.then(|| div().absolute().inset_0().border_2().border_color(rgb(t.accent))))
            .children(self.question(cx))
    }
}

#[cfg(test)]
impl PackWindow {
    /// Something is still being read, looked up, drawn or made.
    pub fn restless(&self) -> bool {
        self.reading > 0 || self.looking > 0 || self.saving.is_some()
    }

    pub fn test_change(&mut self, window: &mut Window, cx: &mut Context<Self>, f: impl FnOnce(&mut Plan)) {
        self.change(None, window, cx, |p, _| f(p));
    }

    pub fn test_halt(&mut self) {
        self.halt();
    }

    pub fn test_may_close(&mut self, cx: &mut Context<Self>) -> bool {
        self.may_close(cx)
    }

    pub fn test_stop_and_close(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.stop_and_close(window, cx);
    }

    pub fn test_look_again(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.look_again(window, cx);
    }
}

/// Text that can be selected and copied, and not changed: a few lines, and more by scrolling.
pub(super) struct ErrorBox {
    text: SharedString,
    focus: FocusHandle,
    from: usize,
    to: usize,
    dragging: bool,
    layout: Option<TextLayout>,
}

impl ErrorBox {
    fn new(cx: &mut Context<Self>) -> Self {
        Self { text: "".into(), focus: cx.focus_handle().tab_index(0).tab_stop(true), from: 0, to: 0, dragging: false, layout: None }
    }

    fn set(&mut self, t: String, cx: &mut Context<Self>) {
        if self.text != t {
            (self.text, self.from, self.to, self.dragging) = (t.into(), 0, 0, false);
            cx.notify();
        }
    }

    #[cfg(test)]
    pub fn says(&self) -> Vec<String> {
        self.text.lines().map(Into::into).collect()
    }

    fn at(&self, p: Point<Pixels>) -> usize {
        let i = self.layout.as_ref().map_or(0, |l| l.index_for_position(p).unwrap_or_else(|i| i)).min(self.text.len());
        (0..=i).rev().find(|i| self.text.is_char_boundary(*i)).unwrap_or(0)
    }
}

impl Render for ErrorBox {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let t = th();
        let (a, b) = (self.from.min(self.to), self.from.max(self.to));
        let lit = (a < b).then(|| (a..b, HighlightStyle { background_color: Some(rgb(t.selected).into()), ..Default::default() }));
        let words = StyledText::new(self.text.clone()).with_highlights(lit);
        self.layout = (!self.text.is_empty()).then(|| words.layout().clone());
        div().id("pack-errors").debug_selector(|| "pack-errors".into()).track_focus(&self.focus).w_full().h(s(44.0)).px(s(8.0)).py(s(3.0)).overflow_y_scroll().rounded(s(t.r_button)).bg(rgb(t.field)).border_1()
            .border_color(rgb(if self.focus.is_focused(window) { t.focus } else { t.raised_edge })).cursor(CursorStyle::IBeam).text_size(s(t.size_list)).line_height(s(18.0)).text_color(rgb(t.bad))
            .on_mouse_down(MouseButton::Left, cx.listener(|m, e: &MouseDownEvent, w, cx| {
                w.focus(&m.focus, cx);
                let i = m.at(e.position);
                (m.from, m.to, m.dragging) = if e.click_count > 1 { (0, m.text.len(), false) } else { (if e.modifiers.shift { m.from } else { i }, i, true) };
                cx.stop_propagation();
                cx.notify();
            }))
            .on_mouse_move(cx.listener(|m, e: &MouseMoveEvent, _, cx| if m.dragging && e.pressed_button == Some(MouseButton::Left) {
                m.to = m.at(e.position);
                cx.notify();
            }))
            .on_mouse_up(MouseButton::Left, cx.listener(|m, _, _, _| m.dragging = false))
            .on_mouse_up_out(MouseButton::Left, cx.listener(|m, _, _, _| m.dragging = false))
            .on_key_down(cx.listener(|m, e: &KeyDownEvent, _, cx| {
                if !e.keystroke.modifiers.control {
                    return;
                }
                let (a, b) = (m.from.min(m.to), m.from.max(m.to));
                match e.keystroke.key.as_str() {
                    "a" => (m.from, m.to) = (0, m.text.len()),
                    "c" if a < b => cx.write_to_clipboard(ClipboardItem::new_string(m.text[a..b].to_string())),
                    "c" => {}
                    _ => return,
                }
                cx.stop_propagation();
                cx.notify();
            }))
            .children((!self.text.is_empty()).then_some(words))
    }
}
