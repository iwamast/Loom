//! Quick look: a wgpu 3D view over a GPUI window. `quicklook <mesh> child|popup [--auto]`
//! Space: toggle, left drag: rotate, middle drag: pan, wheel: zoom, Enter: open a separate viewer window.
use gpui::*;
use raw_window_handle::{HasWindowHandle, RawWindowHandle};
use spike_app::view3d::{Kind, View3d};
use spike_core::render::{Gpu, GpuMesh};
use std::path::PathBuf;
use std::sync::atomic::{AtomicBool, AtomicIsize, Ordering::*};
use std::sync::{Arc, Mutex, OnceLock};
use std::time::{Duration, Instant};
use windows::Win32::Foundation::*;
use windows::Win32::Graphics::{Dwm::DwmFlush, Gdi::ClientToScreen};
use windows::Win32::UI::{Shell::*, WindowsAndMessaging::*};

static GPU: OnceLock<Arc<Gpu>> = OnceLock::new();
static MESH: OnceLock<Arc<GpuMesh>> = OnceLock::new();
static POPUP: AtomicIsize = AtomicIsize::new(0);
static CHILD: AtomicBool = AtomicBool::new(false);
static VIEWER: Mutex<Option<Arc<spike_app::view3d::Shared>>> = Mutex::new(None);
static VIEWER_HWND: AtomicIsize = AtomicIsize::new(0);

fn h(v: isize) -> HWND {
    HWND(v as *mut _)
}

/// Centred 60% of the main window's client area; screen coords for a popup.
fn placement(main: HWND, child: bool) -> RECT {
    unsafe {
        let mut c = RECT::default();
        let _ = GetClientRect(main, &mut c);
        let mut o = POINT::default();
        if !child {
            let _ = ClientToScreen(main, &mut o);
        }
        let (w, hh) = (c.right * 6 / 10, c.bottom * 6 / 10);
        let (x, y) = (o.x + (c.right - w) / 2, o.y + (c.bottom - hh) / 2);
        RECT { left: x, top: y, right: x + w, bottom: y + hh }
    }
}

/// Runs inside the main window's own message handling, before the move loop continues.
unsafe extern "system" fn follow(main: HWND, msg: u32, wp: WPARAM, lp: LPARAM, _: usize, _: usize) -> LRESULT {
    unsafe {
        let r = DefSubclassProc(main, msg, wp, lp);
        let p = POPUP.load(Relaxed);
        if msg == WM_WINDOWPOSCHANGED && p != 0 && !IsIconic(main).as_bool() {
            let q = placement(main, CHILD.load(Relaxed));
            let _ = SetWindowPos(h(p), None, q.left, q.top, q.right - q.left, q.bottom - q.top, SWP_NOZORDER | SWP_NOACTIVATE);
        }
        r
    }
}

fn open_viewer() {
    let r = RECT { left: 200, top: 120, right: 1300, bottom: 920 };
    let v = View3d::new(GPU.get().unwrap().clone(), Kind::TopLevel, None, r, Box::new(|_| {})).unwrap();
    v.shared.set_mesh(MESH.get().unwrap().clone());
    VIEWER_HWND.store(v.hwnd.0 as isize, Relaxed);
    *VIEWER.lock().unwrap() = Some(v.shared);
}

struct Main {
    focus: FocusHandle,
    hwnd: isize,
    child: bool,
    view: Option<View3d>,
}

impl Main {
    fn toggle(&mut self) {
        if let Some(v) = self.view.take() {
            POPUP.store(0, Relaxed);
            unsafe { DestroyWindow(v.hwnd).unwrap() };
            return;
        }
        let kind = if self.child { Kind::Child } else { Kind::Popup };
        let r = placement(h(self.hwnd), self.child);
        let v = View3d::new(GPU.get().unwrap().clone(), kind, Some(h(self.hwnd)), r, Box::new(|_| open_viewer())).unwrap();
        v.shared.set_mesh(MESH.get().unwrap().clone());
        POPUP.store(v.hwnd.0 as isize, Relaxed);
        self.view = Some(v);
    }
}

impl Render for Main {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        div()
            .size_full()
            .track_focus(&self.focus)
            .on_key_down(cx.listener(|m, e: &KeyDownEvent, _, _| match e.keystroke.key.as_str() {
                "space" => m.toggle(),
                "enter" => open_viewer(),
                _ => {}
            }))
            .bg(rgb(0x24405e))
            .text_color(rgb(0xffffff))
            .flex()
            .flex_wrap()
            .children((0..240).map(|i| div().m(px(4.0)).w(px(90.0)).h(px(60.0)).bg(rgb(0x335577)).child(format!("GPUI {i}"))))
    }
}

fn main() {
    let a: Vec<String> = std::env::args().collect();
    let child = a[2] == "child";
    let auto = a.iter().any(|s| s == "--auto");
    CHILD.store(child, Relaxed);
    let path = PathBuf::from(&a[1]);
    let t = Instant::now();
    let gpu = Arc::new(Gpu::new().unwrap());
    let t_gpu = t.elapsed();
    let m = spike_core::mesh::load(&path).unwrap();
    println!("mode={} gpu_init={:.0?} mesh_load={:.0?} tris={}", a[2], t_gpu, t.elapsed() - t_gpu, m.verts.len() / 3);
    let _ = MESH.set(Arc::new(gpu.upload(&m).unwrap()));
    let _ = GPU.set(gpu);
    gpui_platform::application().with_quit_mode(QuitMode::LastWindowClosed).run(move |cx: &mut App| {
        let bounds = Bounds::centered(None, size(px(1200.0), px(800.0)), cx);
        cx.open_window(
            WindowOptions { window_bounds: Some(WindowBounds::Windowed(bounds)), inactive_frame_interval: None, ..Default::default() },
            move |window, cx| {
                window.set_window_title("Cliotheca spike: quicklook");
                let RawWindowHandle::Win32(raw) = HasWindowHandle::window_handle(window).unwrap().as_raw() else { panic!() };
                let hwnd = raw.hwnd.get();
                unsafe { SetWindowSubclass(h(hwnd), Some(follow), 1, 0).unwrap() };
                let view = cx.new(|cx| Main { focus: cx.focus_handle(), hwnd, child, view: None });
                let f = view.read(cx).focus.clone();
                window.focus(&f, cx);
                let v2 = view.clone();
                window.on_next_frame(move |_, cx| {
                    v2.update(cx, |m, _| {
                        m.toggle();
                        if auto {
                            let sh = m.view.as_ref().unwrap().shared.clone();
                            std::thread::spawn(move || autotest(hwnd, child, sh));
                        }
                    })
                });
                view
            },
        )
        .detach_and_log_err(cx);
        cx.activate(true);
    });
}

fn err_px(main: HWND, view: HWND, child: bool) -> i32 {
    unsafe {
        let (mut r, mut o) = (RECT::default(), POINT::default());
        let _ = GetWindowRect(view, &mut r);
        let mut q = placement(main, false);
        let _ = ClientToScreen(main, &mut o);
        if child {
            let c = placement(main, true);
            q = RECT { left: c.left + o.x, top: c.top + o.y, right: c.right + o.x, bottom: c.bottom + o.y };
        }
        (r.left - q.left).abs().max((r.top - q.top).abs()).max((r.right - q.right).abs()).max((r.bottom - q.bottom).abs())
    }
}

/// Posts messages to our own windows only; the real cursor is never moved.
fn autotest(main: isize, child: bool, sh: Arc<spike_app::view3d::Shared>) {
    std::thread::sleep(Duration::from_millis(1500));
    let view = POPUP.load(Relaxed);
    println!("quicklook first 3D frame: {:.0?} ms after open", sh.stats.lock().unwrap().first_frame);
    unsafe {
        let l = |x: i32, y: i32| LPARAM(((y as isize) << 16) | (x as isize & 0xffff));
        let reset = |s: &spike_app::view3d::Shared| *s.stats.lock().unwrap() = Default::default();
        // 1. Drag rotate, one mouse message per display refresh, 3 s.
        reset(&sh);
        let before = sh.camera();
        let _ = PostMessageW(Some(h(view)), WM_LBUTTONDOWN, WPARAM(1), l(200, 200));
        let t = Instant::now();
        let mut n = 0;
        while t.elapsed().as_secs_f64() < 3.0 {
            let _ = DwmFlush();
            n += 1;
            let _ = PostMessageW(Some(h(view)), WM_MOUSEMOVE, WPARAM(1), l(200 + n % 400, 200));
        }
        let _ = PostMessageW(Some(h(view)), WM_LBUTTONUP, WPARAM(0), l(200, 200));
        std::thread::sleep(Duration::from_millis(100));
        let s = sh.stats.lock().unwrap().clone();
        println!("drag: sent={n} frames={} fps={:.0} yaw {:.2}->{:.2}\n  input->present {}\n  input->gpu_done {}", s.frames, s.frames as f64 / 3.0, before.yaw, sh.camera().yaw, spike_app::dist(&s.present), spike_app::dist(&s.gpu_done));
        // 2. Wheel zoom.
        let z = sh.camera().zoom;
        for _ in 0..5 {
            let _ = PostMessageW(Some(h(view)), WM_MOUSEWHEEL, WPARAM(120 << 16), LPARAM(0));
        }
        std::thread::sleep(Duration::from_millis(100));
        println!("wheel: zoom {z:.2} -> {:.2}", sh.camera().zoom);
        sh.set_camera(Default::default());
        // Middle-button pan must move the target and leave the rotation alone.
        let _ = PostMessageW(Some(h(view)), WM_MBUTTONDOWN, WPARAM(0x10), l(200, 200));
        for i in 1..=20 {
            let _ = PostMessageW(Some(h(view)), WM_MOUSEMOVE, WPARAM(0x10), l(200 + i * 8, 200 + i * 4));
        }
        let _ = PostMessageW(Some(h(view)), WM_MBUTTONUP, WPARAM(0), l(360, 280));
        let _ = PostMessageW(Some(h(view)), WM_MOUSEMOVE, WPARAM(0), l(10, 10)); // released: no effect
        std::thread::sleep(Duration::from_millis(100));
        println!("pan 160,80px: {:?}", sh.camera());
        std::thread::sleep(Duration::from_secs(2)); // time for a screenshot
        sh.set_camera(Default::default());
        // 3. Move / resize the main window every refresh while sampling both rects at each composition.
        for resize in [false, true] {
            reset(&sh);
            let stop = Arc::new(AtomicBool::new(false));
            let st = stop.clone();
            let sampler = std::thread::spawn(move || {
                let (mut n, mut bad, mut worst) = (0u64, 0u64, 0);
                while !st.load(Relaxed) {
                    let e = err_px(h(main), h(view), child);
                    n += 1;
                    if e > 1 {
                        bad += 1;
                        worst = worst.max(e);
                    }
                    std::hint::spin_loop();
                }
                (n, bad, worst)
            });
            let (mut cost, mut after) = (vec![], 0);
            let t = Instant::now();
            while t.elapsed().as_secs_f64() < 4.0 {
                let _ = DwmFlush();
                let a = t.elapsed().as_secs_f64() * 3.0;
                let (x, y) = (300 + (a.sin() * 200.0) as i32, 100 + ((a * 1.3).sin() * 60.0) as i32);
                let (w, hh) = if resize { (1000 + (a.sin() * 250.0) as i32, 700 + (a.cos() * 120.0) as i32) } else { (0, 0) };
                let c = Instant::now();
                let f = SWP_NOZORDER | SWP_NOACTIVATE | if resize { SWP_NOMOVE } else { SWP_NOSIZE };
                let _ = SetWindowPos(h(main), None, x, y, w, hh, f);
                cost.push(c.elapsed().as_secs_f64() * 1e3);
                after = after.max(err_px(h(main), h(view), child));
            }
            stop.store(true, Relaxed);
            let (n, bad, worst) = sampler.join().unwrap();
            let s = sh.stats.lock().unwrap().clone();
            println!(
                "{}: SetWindowPos ms {} | error after each step={after}px | sampled out-of-sync {bad}/{n} ({:.3}% of time, max {worst}px) | 3D frames={} errors={:?}",
                if resize { "resize" } else { "move" }, spike_app::dist(&cost), bad as f64 * 100.0 / n as f64, s.frames, s.errors
            );
        }
        // 4. Enter in the main window opens the separate viewer with the same renderer.
        let _ = PostMessageW(Some(h(main)), WM_KEYDOWN, WPARAM(0x0D), LPARAM(1));
        std::thread::sleep(Duration::from_millis(1200));
        match VIEWER.lock().unwrap().as_ref() {
            Some(v) => println!("Enter: viewer first frame {:.0?} ms", v.stats.lock().unwrap().first_frame),
            None => println!("Enter: viewer did NOT open"),
        }
        println!("mem (ws, private, peak) MB {:.0?}", spike_app::memory_mb());
        println!("HWND main={main} view={view} viewer={}", VIEWER_HWND.load(Relaxed));
        std::thread::sleep(Duration::from_secs(8)); // time for a screenshot
        std::process::exit(0);
    }
}
