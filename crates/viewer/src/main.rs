#![cfg_attr(not(test), windows_subsystem = "windows")]
//! Viewer process: `loom-viewer <parent window>`. Reads `Cmd` lines, writes `Event` lines,
//! exits when stdin closes. The window thread only handles messages: loading and drawing
//! have their own threads, because a stuck child window would also block the main window's input.
mod blocks;
mod camera;
mod checks;
mod controls;
mod gpu;
mod grid;
mod man;
mod motion;
mod orbit;
mod skin;
mod stage;

use camera::{Camera, Flat};
use loom_viewer::{Cmd, Count, Cover, Event, Fabric, Info, Look, Opts, Paint, STRIP, Slot, Solid, Stage, Take, Texture};
use controls::{Button, Drag, With};
use glam::{Vec2, Vec3};
use gpu::{Content, Gpu};
use motion::{Play, Reel};
use orbit::Orbit;
use skin::{Panorama, Skin, Want};
use raw_window_handle::{RawWindowHandle, Win32WindowHandle, WindowsDisplayHandle};
use std::collections::{HashMap, VecDeque};
use std::io::{BufRead, Write};
use std::num::NonZeroIsize;
use std::path::{Path, PathBuf};
use loom_media::film::{self, Film};
use loom_media::{inside, pdf, psd};
use loom_media::tex::Decoded;
use std::sync::atomic::{AtomicBool, Ordering::Relaxed};
use std::sync::{Arc, Condvar, LazyLock, Mutex, OnceLock};
use windows::Win32::Foundation::*;
use windows::Win32::Graphics::Dwm::{DWMWA_CLOAKED, DwmFlush, DwmGetWindowAttribute};
use windows::Win32::Graphics::Gdi::{CreateSolidBrush, MONITOR_DEFAULTTONULL, MonitorFromPoint, ScreenToClient, ValidateRect};
use windows::Win32::System::LibraryLoader::GetModuleHandleW;
use windows::Win32::UI::HiDpi::{DPI_AWARENESS_CONTEXT_PER_MONITOR_AWARE_V2, SetProcessDpiAwarenessContext};
use windows::Win32::UI::Input::KeyboardAndMouse::{GetAsyncKeyState, ReleaseCapture, SetCapture, VK_MENU, VK_SHIFT};
use windows::Win32::UI::WindowsAndMessaging::*;
use windows::core::w;

struct Shown {
    seq: u64,
    path: PathBuf,
    info: Info,
    content: Content,
    /// It moves. The content is its first frame.
    film: Option<Film>,
}

#[derive(Default)]
struct State {
    cam: Camera,
    flat: Flat,
    /// The same for UVs.
    uv: Flat,
    opts: Opts,
    /// This is the window of a model, with a camera of its own.
    stage: Option<Stage>,
    orbit: Orbit,
    /// Turns of the wheel since the last picture, and where: what is under the mouse is found while drawing.
    zoom: Option<(f32, Vec2)>,
    /// Flying since the last picture was drawn.
    fly: Option<std::time::Instant>,
    size: (u32, u32),
    shown: Option<Arc<Shown>>,
    dirty: bool,
    job: Option<(u64, PathBuf, bool, u32)>,
    /// The newest request; results of older ones are thrown away.
    latest: u64,
    skins: Skins,
    /// The one that is seen, the newest one that was asked for, and whether the mouse has turned it.
    sky: Option<(PathBuf, Arc<Panorama>)>,
    want_sky: Option<PathBuf>,
    turned: bool,
    play: Play,
    /// When it was last moved on.
    played: Option<std::time::Instant>,
    /// Around what moves, as it is now.
    around: Option<(Vec3, Vec3)>,
}

/// Pictures on the surface of the model that is shown.
#[derive(Default)]
struct Skins {
    /// As in `Info::textures`, and then for `covers`.
    all: Vec<Option<Arc<Skin>>>,
    covers: Vec<Option<Cover>>,
    fabrics: Vec<Fabric>,
    /// Counts up with every change of these.
    count: u64,
    /// Also while the next model comes: it may have the same ones.
    kept: HashMap<PathBuf, (Stamp, Arc<Skin>)>,
    /// Files, and the places that each is for.
    wanted: VecDeque<Job>,
    workers: usize,
}

struct Job {
    path: PathBuf,
    stamp: Stamp,
    places: Vec<usize>,
    want: Want,
}

type Stamp = Option<(std::time::SystemTime, u64)>;

fn stamp(p: &Path) -> Stamp {
    let m = std::fs::metadata(p).ok()?;
    Some((m.modified().ok()?, m.len()))
}

impl State {
    /// What dragging and the wheel move if it is flat, with its size and that of the window.
    fn plane(&mut self) -> Option<(&mut Flat, Vec2, Vec2)> {
        if let Some((i, v)) = self.image() {
            return Some((&mut self.flat, i, v));
        }
        let v = Vec2::new(self.size.0 as f32, self.size.1 as f32);
        let look = self.stage.as_ref().map_or(self.opts.look, |s| s.look);
        (look == Look::Uv && self.shown.is_some()).then_some((&mut self.uv, Vec2::splat(gpu::UV_ROOM), v))
    }

    fn frame(&mut self) {
        if let Some(Content::Model(m)) = self.shown.as_deref().map(|s| &s.content) {
            let (min, max) = self.around.unwrap_or_else(|| m.room(self.stage.as_ref().map_or(0, |s| s.lod), None));
            self.orbit.frame((min + max) * 0.5, ((max - min).length() * 0.5).max(1e-5), self.size);
        }
    }

    /// Whether the animation runs where one can see it.
    fn plays(&self) -> bool {
        self.play.on && !UNSEEN.load(Relaxed) && self.size.0 > 0 && self.size.1 > 0 && self.shown.as_ref().is_some_and(|s| !s.info.takes.is_empty())
    }

    /// Size of the whole (possibly tiled) image and of the window, if a texture is shown.
    fn image(&self) -> Option<(Vec2, Vec2)> {
        let Content::Tex(t) = &self.shown.as_ref()?.content else { return None };
        Some((t.size * self.opts.tiles as f32, Vec2::new(self.size.0 as f32, self.size.1 as f32)))
    }
}

#[derive(Default)]
struct Shared {
    state: Mutex<State>,
    draw: Condvar,
    load: Condvar,
}

static S: LazyLock<Shared> = LazyLock::new(Default::default);
/// Nothing was drawn, since nobody would have seen it.
static UNSEEN: AtomicBool = AtomicBool::new(false);
static GPU: OnceLock<Result<Gpu, String>> = OnceLock::new();

fn gpu() -> Result<&'static Gpu, String> {
    GPU.get_or_init(|| Gpu::new().map_err(|e| format!("GPU を初期化できません: {e:#}"))).as_ref().map_err(Clone::clone)
}

fn change(f: impl FnOnce(&mut State)) {
    let mut s = S.state.lock().unwrap();
    f(&mut s);
    s.dirty = true;
    S.draw.notify_one();
}

fn send(e: &Event) {
    let mut line = serde_json::to_vec(e).unwrap();
    line.push(b'\n');
    let mut out = std::io::stdout().lock();
    if out.write_all(&line).and_then(|_| out.flush()).is_err() {
        std::process::exit(0); // the main window is gone
    }
}

fn command(c: Cmd) {
    match c {
        Cmd::Stage(new) => change(|s| {
            // Another side: the same place, as large as before.
            s.orbit.view = new.view;
            if s.want_sky != new.light.image {
                s.want_sky = new.light.image.clone();
                match &s.want_sky {
                    Some(p) => {
                        let p = p.clone();
                        std::thread::spawn(move || load_sky(p));
                    }
                    None => s.sky = None,
                }
            }
            if new.paint != Paint::Materials {
                s.skins.wanted.clear();
            }
            if new.paint == Paint::Colors {
                want_colors(s);
            }
            s.stage = Some(new);
        }),
        Cmd::Open { seq, path, keep, page } => {
            let mut s = S.state.lock().unwrap();
            s.latest = seq;
            s.skins.wanted.clear();
            s.job = Some((seq, path, keep, page));
            S.load.notify_one();
        }
        Cmd::Textures { seq, files, covers, fabrics } => textures(seq, files, covers, fabrics),
        Cmd::Tones { path } => drop(std::thread::spawn(move || {
            // One after the other, as each may be large.
            static ONE: Mutex<()> = Mutex::new(());
            let _one = ONE.lock();
            let r = std::panic::catch_unwind(|| loom_media::tones::read(&path)).unwrap_or_else(|_| Err(anyhow::anyhow!("decoder panicked")));
            send(&Event::Tones { tones: r.map_err(|e| said(&e)), path });
        })),
        Cmd::Opts(o) => change(|s| {
            if o.tiles != s.opts.tiles {
                s.flat = Flat::default();
            }
            s.opts = o;
        }),
        Cmd::Fit => change(|s| {
            (s.cam, s.flat, s.uv) = Default::default();
            s.frame();
        }),
        Cmd::Play { turn, on, take, from } => change(|s| {
            let Some(t) = s.shown.as_ref().and_then(|x| x.info.takes.get(take)).cloned() else { return };
            if !s.play.on {
                s.played = None;
            }
            let at = from.map_or(if s.play.take == take { s.play.frame } else { t.start as f64 }, f64::from).clamp(t.start as f64, t.end as f64);
            // From the end it can only go on from the beginning.
            let frame = if !on { at.round() } else if at >= t.end as f64 { t.start as f64 } else { at };
            s.play = Play { turn, on, take, frame };
        }),
        Cmd::ActualSize => change(|s| s.flat.zoom = Some(1.0)),
        Cmd::Close => change(|s| {
            s.latest = u64::MAX;
            s.job = None;
            s.shown = None;
            s.skins = Skins { count: s.skins.count + 1, workers: s.skins.workers, ..Default::default() };
        }),
    }
}

/// Colours of vertices are only read when somebody wants to see them: once more from the file, beside everything else.
fn want_colors(s: &State) {
    let Some(x) = s.shown.clone().filter(|x| x.info.colors) else { return };
    std::thread::spawn(move || {
        let Content::Model(m) = &x.content else { return };
        let mut tried = m.reading.lock().unwrap();
        if m.colors.get().is_some() || std::mem::replace(&mut *tried, true) {
            return;
        }
        let path = x.path.clone();
        let r = std::panic::catch_unwind(|| loom_media::model::colors(&path)).unwrap_or_else(|_| Err(anyhow::anyhow!("decoder panicked")));
        // Of another state of the file, they would not fit.
        if let (Ok(c), Ok(g)) = (r, gpu()) && c.len() as u64 * 16 == m.corners.size() {
            let _ = m.colors.set(g.vertices(bytemuck::cast_slice(&c)));
            change(|_| {});
        }
    });
}

/// The same for where pictures run to the right: only normal maps need that.
fn want_rights(s: &State) {
    let Some(x) = s.shown.clone().filter(|_| s.skins.fabrics.iter().any(|f| f.normal.is_some())) else { return };
    std::thread::spawn(move || {
        let Content::Model(m) = &x.content else { return };
        let mut tried = m.turning.lock().unwrap();
        if !m.has_uvs() || m.rights.get().is_some() || std::mem::replace(&mut *tried, true) {
            return;
        }
        let path = x.path.clone();
        let r = std::panic::catch_unwind(|| loom_media::tangent::read(&path)).unwrap_or_else(|_| Err(anyhow::anyhow!("decoder panicked")));
        if let (Ok(v), Ok(g)) = (r, gpu()) && v.len() as u64 * 16 == m.corners.size() {
            m.lean(g, &v);
            change(|_| {});
        }
    });
}

/// At most so many pictures are read at once: one of 8K takes hundreds of megabytes on its way.
const READERS: usize = 3;

fn said(e: &anyhow::Error) -> String {
    if loom_media::is_busy(e) { "ほかのアプリが書き込み中です".into() } else { format!("{e:#}") }
}

fn textures(seq: u64, files: Vec<Option<PathBuf>>, covers: Vec<Option<Cover>>, fabrics: Vec<Fabric>) {
    let count = files.len();
    let own = S.state.lock().unwrap().shown.as_ref().map_or(0, |x| x.info.textures.len());
    let mut jobs: Vec<Job> = vec![];
    for ((n, path), want) in files.into_iter().enumerate().zip(skin::wants(count, own, &covers, &fabrics)) {
        let Some(path) = path.filter(|_| want != Want::default()) else { continue };
        match jobs.iter_mut().find(|j| j.path == path) {
            Some(j) => {
                j.places.push(n);
                j.want = j.want.with(want);
            }
            None => jobs.push(Job { stamp: stamp(&path), path, places: vec![n], want }),
        }
    }
    // Colours come first: with them a model is recognized.
    jobs.sort_by_key(|j| !j.want.color);
    let mut ready = vec![];
    let mut s = S.state.lock().unwrap();
    if s.latest != seq || s.shown.as_ref().is_none_or(|x| x.seq != seq) {
        return;
    }
    let k = &mut s.skins;
    k.all.resize(count, None);
    (k.covers, k.fabrics) = (covers, fabrics);
    (0..k.all.len()).filter(|n| !jobs.iter().any(|j| j.places.contains(n))).collect::<Vec<_>>().into_iter().for_each(|n| k.all[n] = None);
    k.kept.retain(|p, x| jobs.iter().any(|j| j.path == *p && j.stamp == x.0));
    k.wanted.clear();
    for j in jobs {
        // What was read for something else stays in sight until all of it is there.
        let has = k.kept.get(&j.path).map(|x| x.1.clone());
        for &n in &j.places {
            if let Some(a) = k.all.get_mut(n) {
                a.clone_from(&has);
            }
        }
        match has {
            Some(x) if x.has.with(j.want) == x.has => ready.extend(j.places),
            x => k.wanted.push_back(Job { want: x.map_or(j.want, |x| x.has.with(j.want)), ..j }),
        }
    }
    k.count += 1;
    while k.workers < READERS.min(k.wanted.len()) {
        k.workers += 1;
        std::thread::spawn(read_skins);
    }
    s.dirty = true;
    want_rights(&s);
    S.draw.notify_one();
    drop(s);
    ready.into_iter().for_each(|n| send(&Event::Texture { seq, n, error: None }));
}

/// Until there is nothing left to read.
fn read_skins() {
    loop {
        let (seq, Job { path, stamp, places, want }) = {
            let mut s = S.state.lock().unwrap();
            match s.skins.wanted.pop_front() {
                Some(j) => (s.latest, j),
                None => return s.skins.workers -= 1,
            }
        };
        let r = std::panic::catch_unwind(|| skin::load(gpu().map_err(anyhow::Error::msg)?, &path, want)).unwrap_or_else(|_| Err(anyhow::anyhow!("decoder panicked")));
        if S.state.lock().unwrap().latest != seq {
            continue; // the model is gone
        }
        let error = r.as_ref().err().map(said);
        if let Ok(x) = r.map(Arc::new) {
            change(|s| if s.latest == seq {
                for &n in &places {
                    if let Some(a) = s.skins.all.get_mut(n) {
                        *a = Some(x.clone());
                    }
                }
                s.skins.kept.insert(path, (stamp, x));
                s.skins.count += 1;
            });
        }
        places.into_iter().for_each(|n| send(&Event::Texture { seq, n, error: error.clone() }));
    }
}

fn load_sky(image: PathBuf) {
    // One after the other, and not at all what was given up meanwhile.
    static ONE: Mutex<()> = Mutex::new(());
    let _one = ONE.lock();
    let wanted = |s: &State| s.want_sky.as_ref() == Some(&image);
    if !wanted(&S.state.lock().unwrap()) {
        return;
    }
    let r = std::panic::catch_unwind(|| skin::panorama(gpu().map_err(anyhow::Error::msg)?, &image)).unwrap_or_else(|_| Err(anyhow::anyhow!("decoder panicked")));
    let mut mine = false;
    let r = r.map(|(p, strip)| (Arc::new(p), strip));
    change(|s| if wanted(s) {
        mine = true;
        s.sky = r.as_ref().ok().map(|p| (image.clone(), p.0.clone()));
    });
    match r {
        _ if !mine => {}
        Ok((_, strip)) => {
            debug_assert_eq!(strip.len() as u32, STRIP.0 * STRIP.1 * 3);
            send(&Event::Panorama { image, strip: strip.iter().map(|b| format!("{b:02x}")).collect() })
        }
        Err(e) => send(&Event::NoPanorama { image, error: format!("{e:#}") }),
    }
}

fn clip(c: loom_media::mesh::Clip) -> Take {
    Take { name: c.0, start: c.1, end: c.2, moves: (c.1, c.2) }
}

/// The corners of what only stops things, for those whose shape matters.
type Solids = Vec<Option<Vec<Vec3>>>;

/// Lines are drawn once, with enough pixels to come closer to them.
const PAGE_SIDE: u32 = 4096;

/// Of an Illustrator or PureRef file.
fn drawing(path: &Path, at: u32, gone: &dyn Fn() -> bool) -> anyhow::Result<(Info, Decoded)> {
    let page = if inside::is_ai(path) { pdf::page_apart(path, at, PAGE_SIDE, gone).map_err(Some) } else { Err(None) };
    let (d, info) = match page {
        Ok(p) => (inside::decoded(p.img), Info { page: Some(p.size), at: p.at, pages: p.pages, ..Default::default() }),
        Err(e) => {
            let why = e.as_ref().map(|e| format!("{e:#}"));
            let d = inside::picture(path).map_err(|small| e.filter(|_| !loom_media::is_busy(&small)).unwrap_or(small))?;
            (d, Info { small: true, why, ..Default::default() })
        }
    };
    Ok((Info { width: d.img.width(), height: d.img.height(), channels: d.channels, bits: d.bits, ..info }, d))
}

fn load(path: &Path, page: u32, stage: Option<bool>, gone: &dyn Fn() -> bool) -> anyhow::Result<(Info, Content, Solids, Option<Film>)> {
    // Asked for after decoding: the drawing thread starts the GPU at the same time.
    let ready = || gpu().map_err(anyhow::Error::msg);
    if let Some(colors) = stage.filter(|_| loom_media::is_mesh(path)) {
        let mut m = loom_media::model::load_with(path, colors)?;
        let rig = m.rig.take();
        let takes: Vec<Take> = rig.iter().flat_map(|r| &r.takes).map(|t| Take { name: t.name.clone(), start: t.start, end: t.end, moves: t.moves }).collect();
        use loom_media::roles;
        let name = |p: &loom_media::model::Part| m.nodes[p.node as usize].name.as_str();
        let solid = || m.parts.iter().filter(|p| p.job.solid);
        let solids: Vec<Solid> = solid().map(|p| Solid { name: name(p).into(), lonely: !roles::partner(name(p), m.parts.iter().filter(|p| !p.job.solid).map(name)) }).collect();
        let shapes = solid().map(|p| {
            let s = &m.meshes[p.mesh as usize];
            name(p).to_ascii_uppercase().starts_with("UCX_").then(|| m.corners[s.first as usize..(s.first + s.count) as usize].iter().map(|c| c.pos.into()).collect())
        }).collect();
        let count = |level: u32| {
            let c = m.count(level);
            Count { level, triangles: c.triangles, vertices: c.vertices, parts: c.parts, materials: c.materials, uv_sets: c.uv_sets, size: (c.max - c.min).into(), blunt: c.blunt }
        };
        let first = m.count(0);
        let screen = |v: f32| (loom_media::tex::screen(v) * 255.0 + 0.5) as u8;
        let mut slots: Vec<Slot> = m.materials.iter().map(|x| Slot { name: x.name.clone(), base: x.base, cut: x.cut, color: x.color.map(|c| c.map(screen)) }).collect();
        if slots.is_empty() && m.triangles > 0 {
            slots.push(Slot::default());
        }
        let info = Info {
            lods: m.levels.iter().map(|&l| count(l)).collect(),
            colors: m.parts.iter().any(|p| !p.job.solid && m.meshes[p.mesh as usize].colors),
            blunt: first.blunt,
            triangles: m.triangles,
            curves: m.curves,
            points: m.dots.all.len() as u64,
            vertices: m.vertices,
            parts: first.parts,
            materials: m.materials.len() as u32,
            uv_sets: m.uv_sets,
            size: Some((m.max - m.min).into()),
            meters: m.meters,
            textures: m.textures.iter().map(|t| Texture { rel: t.rel.clone(), abs: t.abs.clone() }).collect(),
            slots,
            bones: rig.as_ref().map_or(0, |r| r.bones.len() as u32),
            fps: rig.as_ref().map_or(0.0, |r| r.fps),
            takes,
            solids,
            ..Default::default()
        };
        let on = stage::upload(ready()?, &m, rig)?;
        *on.marks.lock().unwrap() = info.solids.iter().map(|s| s.lonely).collect();
        return Ok((info, Content::Model(on), shapes, None));
    }
    if loom_media::is_mesh(path) {
        let m = loom_media::mesh::load(path, true)?;
        let info = Info {
            triangles: m.verts.len() as u64 / 3,
            curves: m.curves,
            points: m.dots.all.len() as u64,
            vertices: m.vertices,
            parts: m.parts,
            materials: m.materials,
            uv_sets: m.uv_sets,
            size: Some((m.max - m.min).into()),
            meters: m.meters,
            fps: m.clips.0,
            takes: m.clips.1.iter().cloned().map(clip).collect(),
            ..Default::default()
        };
        return Ok((info, Content::Mesh(ready()?.upload_mesh(&m)?), vec![], None));
    }
    if inside::is_ai(path) || inside::is_pur(path) {
        let (info, d) = drawing(path, page, gone)?;
        return Ok((info, Content::Tex(ready()?.upload_texture(d, false)?), vec![], None));
    }
    let d = loom_media::tex::decode(path, true)?;
    let (width, height) = Some(path).filter(|p| psd::is_psd(p)).and_then(psd::size).unwrap_or((d.img.width(), d.img.height()));
    let data = loom_media::tex::is_data(path);
    let tones = loom_media::tones::Tones { width, height, ..loom_media::tones::count(&d, data, loom_media::tones::space(path)) };
    let film = Film::open(path);
    let takes = film.iter().map(|f| Take { start: 1, end: f.frames() as i32, moves: (1, f.frames() as i32), ..Default::default() }).collect();
    let fps = film.as_ref().map_or(0.0, |f| f.frames() as f64 / f.seconds());
    let info = Info { width, height, channels: d.channels, bits: d.bits, float: d.float, tones: Some(tones), takes, fps, ..Default::default() };
    Ok((info, Content::Tex(ready()?.upload_texture(d, data)?), vec![], film))
}

fn load_loop() {
    loop {
        let (seq, path, keep, page) = {
            let mut s = S.state.lock().unwrap();
            loop {
                match s.job.take() {
                    Some(j) => break j,
                    None => s = S.load.wait(s).unwrap(),
                }
            }
        };
        let stage = S.state.lock().unwrap().stage.as_ref().map(|s| s.paint == Paint::Colors);
        let r = std::panic::catch_unwind(|| load(&path, page, stage, &|| S.state.lock().unwrap().latest != seq)).unwrap_or_else(|_| Err(anyhow::anyhow!("decoder panicked")));
        if S.state.lock().unwrap().latest != seq {
            continue;
        }
        match r {
            Ok((info, content, solids, film)) => { change(|s| {
                if s.latest == seq {
                    // The same file again, with the same pictures: they stay on it until somebody says otherwise.
                    if !(keep && s.shown.as_ref().is_some_and(|x| x.info.textures == info.textures)) {
                        (s.skins.all, s.skins.covers, s.skins.fabrics) = (vec![None; info.textures.len()], vec![], vec![]);
                    }
                    if s.stage.as_ref().is_some_and(|t| t.paint != Paint::Materials) {
                        s.skins.kept.clear();
                    }
                    s.skins.count += 1;
                    let old = s.shown.take();
                    // Another picture of the same thing: the same part of it stays in sight, however many pixels it has.
                    if let (true, Some(Content::Tex(a)), Content::Tex(b)) = (keep, old.as_ref().map(|o| &o.content), &content) {
                        s.flat.resize(a.size, b.size);
                    }
                    match old.filter(|_| keep) {
                        Some(o) => s.play.keep(&o.info.takes, &info.takes),
                        None => s.play = Play { turn: s.play.turn, on: film.is_some(), frame: info.takes.first().map_or(0.0, |t| t.start as f64), ..Default::default() },
                    }
                    s.around = None;
                    s.shown = Some(Arc::new(Shown { seq, path, info, content, film }));
                    if !keep {
                        // Another model begins with its first level of detail; the app knows.
                        s.stage.iter_mut().for_each(|t| t.lod = 0);
                        (s.cam, s.flat, s.uv) = Default::default();
                        s.orbit = Orbit { view: s.orbit.view, ..Default::default() };
                        s.frame();
                    }
                    // Asked for while this was being read.
                    if s.stage.as_ref().is_some_and(|t| t.paint == Paint::Colors) {
                        want_colors(s);
                    }
                }
            });
                look_over(seq, solids);
            }
            Err(e) => {
                // The same file, half written: what was seen of it stays.
                if !(keep && stage.is_some()) {
                    change(|s| s.shown = None);
                }
                // A file with nothing but bones still has a length.
                let clips = if stage.is_some() { None } else { loom_media::mesh::clips(&path).ok().filter(|c| !c.1.is_empty()) };
                let (error, info) = match clips {
                    Some((fps, takes)) => ("骨だけのファイルです。動きは 3D ビューア（Enter）で見られます".into(), Some(Info { takes: takes.into_iter().map(clip).collect(), fps, ..Default::default() })),
                    None => (format!("{e:#}"), None),
                };
                send(&Event::Failed { seq, busy: loom_media::is_busy(&e), error, info });
            }
        }
    }
}

/// What Unreal Engine would not take. Nobody has to wait for it.
fn look_over(seq: u64, solids: Solids) {
    if solids.is_empty() {
        return;
    }
    let flaws: Vec<_> = solids.iter().map(|s| s.as_ref().map_or((false, false), |s| loom_media::roles::flaws(s))).collect();
    change(|s| if let Some(Content::Model(m)) = s.shown.as_deref().filter(|x| x.seq == seq).map(|x| &x.content) {
        m.marks.lock().unwrap().iter_mut().zip(&flaws).for_each(|(m, f)| *m |= f.0 || f.1);
    });
    send(&Event::Flaws { seq, flaws });
}

/// Whether nothing of the window can be seen: minimized, on another desktop, or wholly behind others. Windows does not
/// tell a window inside of another one about that.
fn hidden(hwnd: isize) -> bool {
    let h = HWND(hwnd as *mut _);
    unsafe {
        let root = GetAncestor(h, GA_ROOT);
        if IsIconic(root).as_bool() || !IsWindowVisible(h).as_bool() {
            return true;
        }
        let mut cloaked = 0u32;
        let _ = DwmGetWindowAttribute(root, DWMWA_CLOAKED, (&raw mut cloaked).cast(), 4);
        let mut r = RECT::default();
        if cloaked != 0 || GetWindowRect(h, &mut r).is_err() {
            return cloaked != 0;
        }
        // One may look through a layered window.
        let covers = |w: HWND| !w.is_invalid() && w != root && GetWindowLongW(w, GWL_EXSTYLE) as u32 & WS_EX_LAYERED.0 == 0;
        let at = |a: i32, b: i32, k: i32| a + (b - a - 1) * k / 6;
        (0..49).all(|i| {
            let p = POINT { x: at(r.left, r.right, i % 7), y: at(r.top, r.bottom, i / 7) };
            // Beyond all screens there is nothing.
            MonitorFromPoint(p, MONITOR_DEFAULTTONULL).is_invalid() || covers(GetAncestor(WindowFromPoint(p), GA_ROOT))
        })
    }
}

fn draw_loop(hwnd: isize) {
    let Ok(g) = gpu() else { return }; // every load reports the reason
    let target = wgpu::SurfaceTargetUnsafe::RawHandle {
        raw_display_handle: Some(WindowsDisplayHandle::new().into()),
        raw_window_handle: RawWindowHandle::Win32(Win32WindowHandle::new(NonZeroIsize::new(hwnd).unwrap())),
    };
    // Safety: the process ends together with the window.
    let Ok(surface) = (unsafe { g.instance.create_surface_unsafe(target) }) else { return };
    let caps = surface.get_capabilities(&g.adapter);
    let mode = [wgpu::PresentMode::Mailbox, wgpu::PresentMode::Fifo].into_iter().find(|m| caps.present_modes.contains(m));
    let (mut configured, mut targets) = ((0, 0), None);
    let (mut told, mut told_zoom, mut empty) = (0, 0.0, false);
    let (mut pipes, mut letters) = (None, None::<stage::Letters>);
    // For which model, state of its pictures, and paint it was made.
    let mut dress = None::<((u64, u64, Paint, bool), skin::Dress)>;
    let (mut reel, mut level) = (Reel::default(), 0);
    // Of what moves, which frame is on the GPU. None: the first one.
    let mut screen = None::<(u64, film::Reel, usize, Option<Content>)>;
    // What was said last about the frame, and when.
    let mut told_frame = ((0u64, 0u64, 0usize, 0i32, false), std::time::Instant::now());
    let (mut looked, pause) = (std::time::Instant::now(), std::time::Duration::from_millis(200));
    loop {
        // An animation that nobody sees stands still until somebody does.
        if looked.elapsed() > pause && S.state.lock().unwrap().plays() {
            while hidden(hwnd) {
                let mut s = S.state.lock().unwrap();
                s.played = None;
                s = S.draw.wait_timeout(s, pause).unwrap().0;
                if s.dirty || !s.plays() {
                    break;
                }
            }
            looked = std::time::Instant::now();
        }
        let (cam, flat, uv, opts, size, shown, zoom, mut staged, skins, turned, play) = {
            let mut s = S.state.lock().unwrap();
            while !s.dirty && !s.plays() {
                s.played = None;
                let Some(since) = s.fly else {
                    s = S.draw.wait(s).unwrap();
                    continue;
                };
                // Nothing tells about keys here: they go to the window around this one.
                s = S.draw.wait_timeout(s, std::time::Duration::from_millis(8)).unwrap().0;
                let to = keys();
                if s.fly.is_some() {
                    s.fly = Some(std::time::Instant::now());
                    if to != Vec3::ZERO {
                        s.orbit.fly(to, since.elapsed().as_secs_f32().min(0.1));
                        s.dirty = true;
                    }
                }
            }
            s.dirty = false;
            if s.fly.is_some() && s.plays() {
                let (to, since) = (keys(), s.fly.replace(std::time::Instant::now()).unwrap());
                s.orbit.fly(to, since.elapsed().as_secs_f32().min(0.1));
            }
            if s.plays() {
                let now = std::time::Instant::now();
                let past = s.played.replace(now).map_or(0.0, |t| (now - t).as_secs_f64());
                let (speed, loops) = s.stage.as_ref().map_or((1.0, true), |t| (t.speed as f64, t.loops));
                let shown = s.shown.clone().unwrap();
                match &shown.film {
                    // If it cannot be read fast enough, it is seen slower than it is meant.
                    Some(f) => s.play.frame = 1.0 + f.after(s.play.frame - 1.0, past.min(0.1)),
                    None => s.play.go(past, &shown.info.takes, shown.info.fps, speed, loops),
                }
            }
            let zoom = s.image().map(|(i, v)| s.flat.scale(i, v));
            (s.cam, s.flat, s.uv, s.opts, s.size, s.shown.clone(), zoom, s.stage.clone().map(|t| (t, s.orbit, s.zoom.take(), s.sky.as_ref().map(|k| k.1.clone()))), (s.skins.count, s.skins.all.clone(), s.skins.covers.clone(), s.skins.fabrics.clone()), std::mem::take(&mut s.turned), s.play)
        };
        if size.0 == 0 || size.1 == 0 {
            continue;
        }
        // Vertex colours that are not there, or not yet.
        if let (Some(t), Some(Content::Model(m))) = (&mut staged, shown.as_ref().map(|s| &s.content)) && t.0.paint == Paint::Colors && m.colors.get().is_none() {
            t.0.paint = Paint::Clay;
        }
        if configured != size {
            let Some(mut c) = surface.get_default_config(&g.adapter, size.0, size.1) else { continue };
            c.format = g.format;
            c.present_mode = mode.unwrap_or(wgpu::PresentMode::Fifo);
            c.desired_maximum_frame_latency = 1;
            surface.configure(&g.device, &c);
            configured = size;
        }
        if let Some((x, m, r)) = shown.as_ref().and_then(|x| if let Content::Model(m) = &x.content { Some((x, m, &m.motion.as_ref()?.rig)) } else { None }) {
            // If a frame cannot be worked out, the last one stays.
            let (now, turned) = (staged.as_ref().map_or(0, |s| s.0.lod), reel.turn(x.seq, r, play.take, play.frame).unwrap_or(false));
            if turned {
                m.put(g, &reel.pose);
            }
            if turned || now != level {
                level = now;
                let mut s = S.state.lock().unwrap();
                if s.shown.as_ref().is_some_and(|y| y.seq == x.seq) {
                    s.around = Some(m.room(level, Some(&reel.pose)));
                }
            }
        }
        if let Some((x, f)) = shown.as_ref().and_then(|x| Some((x, x.film.as_ref()?))) {
            let s = match &mut screen {
                Some(s) if s.0 == x.seq => s,
                s => s.insert((x.seq, film::Reel::new(f), 0, None)),
            };
            let n = play.frame.max(1.0) as usize - 1;
            if s.2 != n {
                s.2 = n;
                // What cannot be read leaves the last one where it is.
                if let Some(t) = s.1.frame(n).ok().and_then(|i| g.upload_texture(Decoded { img: i.clone().into(), channels: 4, bits: 8, float: false }, loom_media::tex::is_data(&x.path)).ok()) {
                    s.3 = Some(Content::Tex(t));
                }
            }
        } else {
            screen = None;
        }
        use wgpu::CurrentSurfaceTexture as C;
        match surface.get_current_texture() {
            C::Success(t) | C::Suboptimal(t) => {
                let view = t.texture.create_view(&Default::default());
                // While the model is still being read.
                if let Some((st, ..)) = &staged {
                    pipes.get_or_insert_with(|| stage::Pipes::new(g));
                    if letters.as_ref().is_none_or(|l| l.font != st.font) {
                        letters = Some(stage::Letters::new(g, &st.font));
                    }
                }
                match (&staged, shown.as_ref().map(|s| &s.content)) {
                    (Some((st, cam, wheel, sky)), Some(Content::Model(m))) => {
                        let p = pipes.as_ref().unwrap();
                        let key = (shown.as_ref().unwrap().seq, skins.0, st.paint, m.rights.get().is_some());
                        if st.paint == Paint::Colors || st.paint == Paint::Clay && sky.is_none() {
                            dress = None;
                        } else if dress.as_ref().is_none_or(|d| d.0 != key) {
                            dress = Some((key, p.extra(g).dress(g, &m.materials, m.has_uvs(), &skins.1, &skins.2, &skins.3, key.3, st.paint)));
                        }
                        let mut scene = stage::Scene { model: m, letters: letters.as_ref().unwrap(), cam: *cam, uv, stage: st, dress: dress.as_ref().map(|d| &d.1), sky: sky.as_deref(), pose: m.motion.is_some().then_some(&reel.pose) };
                        if let Some((f, at)) = wheel {
                            let on = p.pick(g, size, &scene, *at);
                            let mut s = S.state.lock().unwrap();
                            let to = on.unwrap_or_else(|| s.orbit.at_target(*at, size));
                            s.orbit.zoom(*f, to);
                            scene.cam = s.orbit;
                        }
                        p.draw(g, &view, size, &mut targets, &scene);
                    }
                    (_, c) => g.draw(&view, size, &mut targets, screen.as_ref().and_then(|s| s.3.as_ref()).or(c), cam, flat, uv, opts),
                }
                g.queue.present(t);
                let _ = g.device.poll(wgpu::PollType::wait_indefinitely());
                // Not faster than anybody could see.
                if play.on && unsafe { DwmFlush() }.is_err() {
                    std::thread::sleep(std::time::Duration::from_millis(8));
                }
            }
            C::Occluded => UNSEEN.store(true, Relaxed), // drawn again when it becomes visible
            _ => {
                configured = (0, 0);
                std::thread::sleep(std::time::Duration::from_millis(10));
                change(|_| {});
                continue;
            }
        }
        if let Some((st, ..)) = staged.as_ref().filter(|_| turned) {
            send(&Event::Turned(st.light.turn));
        }
        match &shown {
            Some(s) => {
                empty = false;
                if told != s.seq {
                    told = s.seq;
                    send(&Event::Loaded { seq: s.seq, info: s.info.clone() });
                }
                // Nobody can read more than so many numbers in a second.
                let now = (s.seq, play.turn, play.take, play.frame.floor() as i32, play.on);
                if !s.info.takes.is_empty() && told_frame.0 != now && (!play.on || told_frame.0.4 != play.on || told_frame.1.elapsed().as_millis() >= 30) {
                    told_frame = (now, std::time::Instant::now());
                    send(&Event::Frame { seq: s.seq, turn: play.turn, take: play.take, frame: now.3, on: play.on });
                }
                if let Some(z) = zoom.filter(|z| *z != told_zoom) {
                    told_zoom = z;
                    send(&Event::Zoom(z));
                }
            }
            None if !empty => {
                empty = true;
                (targets, dress) = (None, None);
                drop(skins);
                g.settle(); // frees what was shown before
            }
            None => {}
        }
    }
}

fn xy(l: LPARAM) -> (i32, i32) {
    ((l.0 & 0xffff) as i16 as i32, ((l.0 >> 16) & 0xffff) as i16 as i32)
}

/// Button, what it does in the window of a model, and last position of the drag in progress.
static DRAG: Mutex<Option<(u32, Drag, i32, i32)>> = Mutex::new(None);

fn down(key: u8) -> bool {
    unsafe { GetAsyncKeyState(key as i32) < 0 }
}

/// Where the keys for flying lead: right, up, ahead.
fn keys() -> Vec3 {
    controls::FLY.iter().filter(|k| down(k.0)).map(|k| Vec3::from(k.1)).sum()
}

extern "system" fn wndproc(h: HWND, msg: u32, wp: WPARAM, lp: LPARAM) -> LRESULT {
    unsafe {
        match msg {
            // The other button is only for flying and zooming.
            WM_RBUTTONDOWN | WM_RBUTTONUP if S.state.lock().unwrap().stage.as_ref().is_none_or(|s| s.quick) => {}
            WM_LBUTTONDOWN | WM_MBUTTONDOWN | WM_RBUTTONDOWN => {
                let (x, y) = xy(lp);
                let button = match msg {
                    WM_LBUTTONDOWN => Button::Left,
                    WM_MBUTTONDOWN => Button::Middle,
                    _ => Button::Right,
                };
                {
                    let mut s = S.state.lock().unwrap();
                    let flat = s.orbit.flat() || s.plane().is_some();
                    let does = controls::drag(button, if down(VK_MENU.0 as u8) { With::Alt } else if down(VK_SHIFT.0 as u8) { With::Shift } else { With::Nothing }, flat);
                    s.fly = (does == Drag::Fly).then(std::time::Instant::now);
                    *DRAG.lock().unwrap() = Some((msg, does, x, y));
                }
                S.draw.notify_one();
                SetCapture(h);
                // Clicking a child window does not bring its parent to the front by itself.
                if let Ok(p) = GetParent(h) {
                    let _ = SetForegroundWindow(p);
                }
            }
            WM_LBUTTONUP | WM_MBUTTONUP | WM_RBUTTONUP => {
                // Ignore the release of a button that did not start the current drag.
                let down = match msg {
                    WM_LBUTTONUP => WM_LBUTTONDOWN,
                    WM_MBUTTONUP => WM_MBUTTONDOWN,
                    _ => WM_RBUTTONDOWN,
                };
                let ours = DRAG.lock().unwrap().take_if(|d| d.0 == down).is_some();
                if ours {
                    let _ = ReleaseCapture();
                }
            }
            WM_CAPTURECHANGED => {
                *DRAG.lock().unwrap() = None;
                S.state.lock().unwrap().fly = None;
            }
            WM_MOUSEMOVE => {
                let mut d = DRAG.lock().unwrap();
                if let Some((button, does, x0, y0)) = *d {
                    let (x, y) = xy(lp);
                    *d = Some((button, does, x, y));
                    drop(d);
                    let (dx, dy) = ((x - x0) as f32, (y - y0) as f32);
                    let by = Vec2::new(dx, dy);
                    if by == Vec2::ZERO {
                        return LRESULT(0);
                    }
                    change(|s| if does == Drag::Turn {
                        if let Some(t) = &mut s.stage {
                            t.light.turn = (t.light.turn + dx * 0.4).rem_euclid(360.0);
                            s.turned = true;
                        }
                    } else if let Some((f, i, v)) = s.plane() {
                        f.pan(by, i, v)
                    } else if s.stage.is_some() {
                            let size = s.size;
                            match does {
                                Drag::Rotate => s.orbit.rotate(by),
                                Drag::Pan => s.orbit.pan(by, size),
                                Drag::Fly => s.orbit.look(by),
                                // To the right and up is nearer, as in Maya.
                                Drag::Zoom => s.orbit.zoom(((dx - dy) * 0.006).exp(), s.orbit.target),
                                Drag::Turn => {}
                            }
                    } else if button == WM_MBUTTONDOWN {
                        s.cam.pan(dx, dy, s.size)
                    } else {
                        s.cam.rotate(dx, dy)
                    });
                }
            }
            WM_MOUSEWHEEL => {
                let f = 1.15f32.powf((wp.0 >> 16) as i16 as f32 / 120.0);
                let (x, y) = xy(lp);
                let mut p = POINT { x, y };
                let _ = ScreenToClient(h, &mut p);
                let mut speed = None;
                let at = Vec2::new(p.x as f32, p.y as f32);
                change(|s| if s.fly.is_some() {
                    s.orbit.speed = (s.orbit.speed * f).clamp(0.01, 1000.0);
                    speed = Some(s.orbit.speed);
                } else if let Some((p, i, v)) = s.plane() {
                    p.zoom_at(f, at, i, v)
                } else if s.stage.is_some() {
                    s.zoom = Some((s.zoom.map_or(1.0, |z| z.0) * f, at));
                } else {
                    s.cam.zoom = (s.cam.zoom * f).clamp(0.2, 50.0)
                });
                if let Some(v) = speed {
                    send(&Event::Speed(v));
                }
            }
            WM_SIZE => {
                let (w, hgt) = xy(lp);
                change(|s| s.size = (w as u32, hgt as u32));
            }
            WM_PAINT => {
                let _ = ValidateRect(Some(h), None);
                // Each picture is followed by such a message: to answer all of them would mean drawing without end.
                if UNSEEN.swap(false, Relaxed) {
                    change(|_| {});
                }
            }
            WM_DESTROY => std::process::exit(0),
            _ => return DefWindowProcW(h, msg, wp, lp),
        }
        LRESULT(0)
    }
}

fn main() -> anyhow::Result<()> {
    if pdf::serve() {
        return Ok(());
    }
    let parent: isize = std::env::args().nth(1).and_then(|a| a.parse().ok()).ok_or_else(|| anyhow::anyhow!("no parent"))?;
    unsafe {
        let _ = SetProcessDpiAwarenessContext(DPI_AWARENESS_CONTEXT_PER_MONITOR_AWARE_V2);
        let hinst: HINSTANCE = GetModuleHandleW(None)?.into();
        let class = w!("LoomViewer");
        RegisterClassExW(&WNDCLASSEXW {
            cbSize: size_of::<WNDCLASSEXW>() as u32,
            lpfnWndProc: Some(wndproc),
            hInstance: hinst,
            hCursor: LoadCursorW(None, IDC_ARROW).unwrap_or_default(),
            hbrBackground: CreateSolidBrush(COLORREF(0x131313)),
            lpszClassName: class,
            ..Default::default()
        });
        let parent = HWND(parent as *mut _);
        let style = WS_CHILD | WS_CLIPSIBLINGS;
        let hwnd = CreateWindowExW(WINDOW_EX_STYLE(0), class, w!(""), style, 0, 0, 0, 0, Some(parent), None, Some(hinst), None)?;
        let raw = hwnd.0 as isize;
        send(&Event::Ready { hwnd: raw });
        std::thread::spawn(move || draw_loop(raw));
        // Two, so that a small file does not have to wait for an 8K one that is no longer wanted.
        for _ in 0..2 {
            std::thread::spawn(load_loop);
        }
        std::thread::spawn(|| {
            for line in std::io::stdin().lock().lines() {
                let Ok(line) = line else { break };
                if let Ok(c) = serde_json::from_str(&line) {
                    command(c);
                }
            }
            std::process::exit(0);
        });
        let mut m = MSG::default();
        while GetMessageW(&mut m, None, 0, 0).as_bool() {
            DispatchMessageW(&m);
        }
    }
    Ok(())
}
