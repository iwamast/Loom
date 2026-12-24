//! 10,000 thumbnails in a virtualized GPUI grid. `grid <thumb dir> [--auto]`
use futures::StreamExt;
use gpui::*;
use smallvec::smallvec;
use std::collections::{HashMap, HashSet};
use std::ops::Range;
use std::path::PathBuf;
use std::sync::{Arc, Condvar, Mutex};
use std::time::Instant;

const CELL: f32 = 180.0;
const CACHE: usize = 400;

#[derive(Default)]
struct Queue {
    want: Mutex<Vec<usize>>,
    cv: Condvar,
}

struct Grid {
    paths: Arc<Vec<PathBuf>>,
    cache: HashMap<usize, (Arc<RenderImage>, u64)>,
    pending: HashSet<usize>,
    queue: Arc<Queue>,
    scroll: UniformListScrollHandle,
    cols: usize,
    tick: u64,
    missing: usize,
    render_ms: Vec<f64>,
    // auto test
    auto: bool,
    first_frame: Option<f64>,
    filled: Option<f64>,
    phase: usize,
    phase_start: Instant,
    last: Option<Instant>,
    y: f32,
    dir: f32,
    intervals: Vec<f64>,
    missing_log: Vec<f64>,
}

impl Grid {
    fn new(paths: Vec<PathBuf>, auto: bool, window: &mut Window, cx: &mut Context<Self>) -> Self {
        let paths = Arc::new(paths);
        let queue = Arc::new(Queue::default());
        let (tx, mut rx) = futures::channel::mpsc::unbounded();
        for _ in 0..6 {
            let (q, p, tx) = (queue.clone(), paths.clone(), tx.clone());
            std::thread::spawn(move || loop {
                let i = {
                    let mut w = q.want.lock().unwrap();
                    loop {
                        match w.pop() {
                            Some(i) => break i,
                            None => w = q.cv.wait(w).unwrap(),
                        }
                    }
                };
                let img = image::open(&p[i]).map(|d| {
                    let mut b = d.to_rgba8();
                    b.pixels_mut().for_each(|p| p.0.swap(0, 2)); // GPUI wants BGRA
                    Arc::new(RenderImage::new(smallvec![image::Frame::new(b)]))
                });
                if tx.unbounded_send((i, img.ok())).is_err() {
                    return;
                }
            });
        }
        cx.spawn(async move |this, cx| {
            while let Some(first) = rx.next().await {
                let mut batch = vec![first];
                while let Ok(x) = rx.try_recv() {
                    batch.push(x);
                }
                let ok = this.update(cx, |g, cx| {
                    for (i, img) in batch {
                        g.pending.remove(&i);
                        if let Some(img) = img {
                            g.cache.insert(i, (img, g.tick));
                        }
                    }
                    cx.notify();
                });
                if ok.is_err() {
                    break;
                }
            }
        })
        .detach();
        Self::next_frame(window, cx);
        Self {
            paths, cache: HashMap::new(), pending: HashSet::new(), queue,
            scroll: UniformListScrollHandle::new(), cols: 1, tick: 0, missing: 1, render_ms: vec![],
            auto, first_frame: None, filled: None, phase: 0, phase_start: Instant::now(), last: None,
            y: 0.0, dir: 1.0, intervals: vec![], missing_log: vec![],
        }
    }

    fn next_frame(window: &mut Window, cx: &mut Context<Self>) {
        let e = cx.entity();
        window.on_next_frame(move |w, cx| e.update(cx, |g, cx| g.frame(w, cx)));
    }

    fn frame(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let now = spike_app::ms_since_process_start();
        if self.first_frame.is_none() {
            self.first_frame = Some(now);
        }
        if self.filled.is_none() && self.missing == 0 && self.tick > 0 {
            self.filled = Some(now);
            println!("startup: first_frame={:.0}ms all_visible_thumbs={now:.0}ms cols={} mem(ws,private,peak)={:.0?}", self.first_frame.unwrap(), self.cols, spike_app::memory_mb());
            self.phase_start = Instant::now();
            if !self.auto {
                return;
            }
        }
        if self.filled.is_none() {
            return Self::next_frame(window, cx);
        }
        // Scroll phases: speed in px/s, 6 s each.
        let speeds = [("slow 1000px/s", 1000.0), ("normal 4000px/s", 4000.0), ("fast 20000px/s", 20000.0)];
        let t = Instant::now();
        let dt = self.last.map(|l| (t - l).as_secs_f64());
        self.last = Some(t);
        if let Some(dt) = dt {
            self.intervals.push(dt * 1e3);
            self.missing_log.push(self.missing as f64);
        }
        if self.phase_start.elapsed().as_secs_f64() > 6.0 {
            let mut s = self.intervals.clone();
            s.sort_by(f64::total_cmp);
            let base = s[s.len() / 2];
            let slow = s.iter().filter(|v| **v > base * 1.5).count();
            let miss = self.missing_log.iter().filter(|m| **m > 0.0).count();
            println!(
                "scroll {}: interval_ms {} | >1.5x median: {} ({:.2}%) >16.7ms: {} | render_ms {} | frames with empty cells {:.1}% max_empty={} | mem {:.0?}",
                speeds[self.phase].0, spike_app::dist(&s), slow, slow as f64 * 100.0 / s.len() as f64,
                s.iter().filter(|v| **v > 16.7).count(), spike_app::dist(&self.render_ms),
                miss as f64 * 100.0 / s.len() as f64, self.missing_log.iter().cloned().fold(0.0, f64::max), spike_app::memory_mb()
            );
            self.phase += 1;
            self.intervals.clear();
            self.missing_log.clear();
            self.render_ms.clear();
            self.last = None;
            self.phase_start = Instant::now();
            if self.phase == speeds.len() {
                if std::env::var("GRID_HOLD").is_ok() {
                    // Real-world total: grid + quick look in one process.
                    if let Ok(mesh) = std::env::var("GRID_MESH") {
                        use raw_window_handle::{HasWindowHandle, RawWindowHandle};
                        let RawWindowHandle::Win32(raw) = HasWindowHandle::window_handle(window).unwrap().as_raw() else { panic!() };
                        let gpu = Arc::new(spike_core::render::Gpu::new().unwrap());
                        let m = Arc::new(gpu.upload(&spike_core::mesh::load(mesh.as_ref()).unwrap()).unwrap());
                        let parent = windows::Win32::Foundation::HWND(raw.hwnd.get() as *mut _);
                        let r = windows::Win32::Foundation::RECT { left: 320, top: 180, right: 1280, bottom: 720 };
                        let v = spike_app::view3d::View3d::new(gpu, spike_app::view3d::Kind::Child, Some(parent), r, Box::new(|_| {})).unwrap();
                        v.shared.set_mesh(m);
                    }
                    println!("holding");
                    return;
                }
                cx.quit();
                return;
            }
        }
        let max = (self.paths.len().div_ceil(self.cols) as f32) * CELL - 1000.0;
        self.y += self.dir * speeds[self.phase].1 * dt.unwrap_or(0.0) as f32;
        if self.y > max || self.y < 0.0 {
            self.dir = -self.dir;
            self.y = self.y.clamp(0.0, max);
        }
        self.scroll.0.borrow().base_handle.set_offset(point(px(0.0), px(-self.y)));
        cx.notify();
        Self::next_frame(window, cx);
    }

    fn rows(&mut self, rows: Range<usize>, window: &mut Window, _cx: &mut Context<Self>) -> Vec<Div> {
        let (cols, n) = (self.cols, self.paths.len());
        let vis = rows.start * cols..(rows.end * cols).min(n);
        self.tick += 1;
        self.missing = 0;
        let out = rows
            .map(|r| {
                div().flex().h(px(CELL)).children((r * cols..((r + 1) * cols).min(n)).map(|i| {
                    let cell = div().w(px(CELL)).h(px(CELL)).p(px(5.0));
                    match self.cache.get_mut(&i) {
                        Some((im, used)) => {
                            *used = self.tick;
                            cell.child(img(im.clone()).size_full().object_fit(ObjectFit::Contain))
                        }
                        None => {
                            self.missing += 1;
                            cell.child(div().size_full().bg(rgb(0x303236)))
                        }
                    }
                }))
            })
            .collect();
        // Prefetch one screen either side; the queue is rebuilt so stale requests are dropped.
        let len = vis.len().max(1);
        let ahead = vis.start.saturating_sub(len)..(vis.end + len).min(n);
        if ahead.len() > 1 {
            let mut q = self.queue.want.lock().unwrap();
            for i in q.drain(..) {
                self.pending.remove(&i);
            }
            let mut want: Vec<usize> = ahead.filter(|i| !self.cache.contains_key(i) && !self.pending.contains(i)).collect();
            want.sort_by_key(|i| !vis.contains(i)); // visible first...
            want.reverse(); // ...and popped from the end
            self.pending.extend(&want);
            *q = want;
            drop(q);
            self.queue.cv.notify_all();
        }
        if self.cache.len() > CACHE {
            let mut by_age: Vec<_> = self.cache.iter().map(|(i, (_, t))| (*t, *i)).collect();
            by_age.sort_unstable();
            for (t, i) in by_age.into_iter().take(self.cache.len() - CACHE) {
                if t != self.tick {
                    let (im, _) = self.cache.remove(&i).unwrap();
                    let _ = window.drop_image(im);
                }
            }
        }
        out
    }
}

impl Render for Grid {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        self.cols = ((f32::from(window.viewport_size().width) / CELL) as usize).max(1);
        div().size_full().bg(rgb(0x1b1c1f)).child(
            uniform_list(
                "grid",
                self.paths.len().div_ceil(self.cols),
                cx.processor(|g, r: Range<usize>, w, cx| {
                    let t = Instant::now();
                    let v = g.rows(r, w, cx);
                    g.render_ms.push(t.elapsed().as_secs_f64() * 1e3);
                    v
                }),
            )
            .track_scroll(&self.scroll)
            .size_full(),
        )
    }
}

fn main() {
    let a: Vec<String> = std::env::args().collect();
    let auto = a.iter().any(|s| s == "--auto");
    let mut paths: Vec<_> = spike_core::scan::scan_serial(a[1].as_ref()).into_iter().map(|e| e.path).collect();
    paths.sort();
    println!("items={} listed_at={:.0}ms", paths.len(), spike_app::ms_since_process_start());
    gpui_platform::application().with_quit_mode(QuitMode::LastWindowClosed).run(move |cx: &mut App| {
        let bounds = Bounds::centered(None, size(px(1600.0), px(900.0)), cx);
        cx.open_window(
            WindowOptions {
                window_bounds: Some(WindowBounds::Windowed(bounds)),
                inactive_frame_interval: None,
                ..Default::default()
            },
            move |window, cx| {
                window.set_window_title("Cliotheca spike: grid");
                cx.new(|cx| Grid::new(paths, auto, window, cx))
            },
        )
        .detach_and_log_err(cx);
        cx.activate(true);
    });
}
