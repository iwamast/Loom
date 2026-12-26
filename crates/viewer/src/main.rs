#![cfg_attr(not(test), windows_subsystem = "windows")]
//! Viewer process: `clio-viewer <parent window>`. Reads `Cmd` lines, writes `Event` lines,
//! exits when stdin closes. The window thread only handles messages: loading and drawing
//! have their own threads, because a stuck child window would also block the main window's input.
mod camera;
mod gpu;

use camera::{Camera, Flat};
use clio_viewer::{Cmd, Event, Info, Look, Opts};
use glam::Vec2;
use gpu::{Content, Gpu};
use raw_window_handle::{RawWindowHandle, Win32WindowHandle, WindowsDisplayHandle};
use std::io::{BufRead, Write};
use std::num::NonZeroIsize;
use std::path::{Path, PathBuf};
use std::sync::{Arc, Condvar, LazyLock, Mutex, OnceLock};
use windows::Win32::Foundation::*;
use windows::Win32::Graphics::Gdi::{CreateSolidBrush, ScreenToClient, ValidateRect};
use windows::Win32::System::LibraryLoader::GetModuleHandleW;
use windows::Win32::UI::HiDpi::{DPI_AWARENESS_CONTEXT_PER_MONITOR_AWARE_V2, SetProcessDpiAwarenessContext};
use windows::Win32::UI::Input::KeyboardAndMouse::{ReleaseCapture, SetCapture};
use windows::Win32::UI::WindowsAndMessaging::*;
use windows::core::w;

struct Shown {
    seq: u64,
    info: Info,
    content: Content,
}

#[derive(Default)]
struct State {
    cam: Camera,
    flat: Flat,
    /// The same for UVs.
    uv: Flat,
    opts: Opts,
    size: (u32, u32),
    shown: Option<Arc<Shown>>,
    dirty: bool,
    job: Option<(u64, PathBuf, bool)>,
    /// The newest request; results of older ones are thrown away.
    latest: u64,
}

impl State {
    /// What dragging and the wheel move if it is flat, with its size and that of the window.
    fn plane(&mut self) -> Option<(&mut Flat, Vec2, Vec2)> {
        if let Some((i, v)) = self.image() {
            return Some((&mut self.flat, i, v));
        }
        let v = Vec2::new(self.size.0 as f32, self.size.1 as f32);
        (self.opts.look == Look::Uv && self.shown.is_some()).then_some((&mut self.uv, Vec2::splat(gpu::UV_ROOM), v))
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
        Cmd::Open { seq, path, keep } => {
            let mut s = S.state.lock().unwrap();
            s.latest = seq;
            s.job = Some((seq, path, keep));
            S.load.notify_one();
        }
        Cmd::Opts(o) => change(|s| {
            if o.tiles != s.opts.tiles {
                s.flat = Flat::default();
            }
            s.opts = o;
        }),
        Cmd::Fit => change(|s| (s.cam, s.flat, s.uv) = Default::default()),
        Cmd::ActualSize => change(|s| s.flat.zoom = Some(1.0)),
        Cmd::Close => change(|s| {
            s.latest = u64::MAX;
            s.job = None;
            s.shown = None;
        }),
    }
}

fn load(path: &Path) -> anyhow::Result<(Info, Content)> {
    // Asked for after decoding: the drawing thread starts the GPU at the same time.
    let ready = || gpu().map_err(anyhow::Error::msg);
    if clio_media::is_mesh(path) {
        let m = clio_media::mesh::load(path, true)?;
        let info = Info {
            triangles: m.verts.len() as u64 / 3,
            vertices: m.vertices,
            parts: m.parts,
            materials: m.materials,
            uv_sets: m.uv_sets,
            size: Some((m.max - m.min).into()),
            meters: m.meters,
            ..Default::default()
        };
        return Ok((info, Content::Mesh(ready()?.upload_mesh(&m)?)));
    }
    let d = clio_media::tex::decode(path, true)?;
    let (width, height) = (d.img.width(), d.img.height());
    let info = Info { width, height, channels: d.channels, bits: d.bits, float: d.float, ..Default::default() };
    Ok((info, Content::Tex(ready()?.upload_texture(d, clio_media::tex::is_data(path))?)))
}

fn load_loop() {
    loop {
        let (seq, path, keep) = {
            let mut s = S.state.lock().unwrap();
            loop {
                match s.job.take() {
                    Some(j) => break j,
                    None => s = S.load.wait(s).unwrap(),
                }
            }
        };
        let r = std::panic::catch_unwind(|| load(&path)).unwrap_or_else(|_| Err(anyhow::anyhow!("decoder panicked")));
        if S.state.lock().unwrap().latest != seq {
            continue;
        }
        match r {
            Ok((info, content)) => change(|s| {
                if s.latest == seq {
                    s.shown = Some(Arc::new(Shown { seq, info, content }));
                    if !keep {
                        (s.cam, s.flat, s.uv) = Default::default();
                    }
                }
            }),
            Err(e) => {
                change(|s| s.shown = None);
                send(&Event::Failed { seq, busy: clio_media::is_busy(&e), error: format!("{e:#}") });
            }
        }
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
    loop {
        let (cam, flat, uv, opts, size, shown, zoom) = {
            let mut s = S.state.lock().unwrap();
            while !s.dirty {
                s = S.draw.wait(s).unwrap();
            }
            s.dirty = false;
            let zoom = s.image().map(|(i, v)| s.flat.scale(i, v));
            (s.cam, s.flat, s.uv, s.opts, s.size, s.shown.clone(), zoom)
        };
        if size.0 == 0 || size.1 == 0 {
            continue;
        }
        if configured != size {
            let Some(mut c) = surface.get_default_config(&g.adapter, size.0, size.1) else { continue };
            c.format = g.format;
            c.present_mode = mode.unwrap_or(wgpu::PresentMode::Fifo);
            c.desired_maximum_frame_latency = 1;
            surface.configure(&g.device, &c);
            configured = size;
        }
        use wgpu::CurrentSurfaceTexture as C;
        match surface.get_current_texture() {
            C::Success(t) | C::Suboptimal(t) => {
                let view = t.texture.create_view(&Default::default());
                g.draw(&view, size, &mut targets, shown.as_ref().map(|s| &s.content), cam, flat, uv, opts);
                g.queue.present(t);
                let _ = g.device.poll(wgpu::PollType::wait_indefinitely());
            }
            C::Occluded => {} // drawn again when it becomes visible
            _ => {
                configured = (0, 0);
                std::thread::sleep(std::time::Duration::from_millis(10));
                change(|_| {});
                continue;
            }
        }
        match &shown {
            Some(s) => {
                empty = false;
                if told != s.seq {
                    told = s.seq;
                    send(&Event::Loaded { seq: s.seq, info: s.info.clone() });
                }
                if let Some(z) = zoom.filter(|z| *z != told_zoom) {
                    told_zoom = z;
                    send(&Event::Zoom(z));
                }
            }
            None if !empty => {
                empty = true;
                targets = None;
                g.settle(); // frees what was shown before
            }
            None => {}
        }
    }
}

fn xy(l: LPARAM) -> (i32, i32) {
    ((l.0 & 0xffff) as i16 as i32, ((l.0 >> 16) & 0xffff) as i16 as i32)
}

/// Button (left or middle) and last position of the drag in progress.
static DRAG: Mutex<Option<(u32, i32, i32)>> = Mutex::new(None);

extern "system" fn wndproc(h: HWND, msg: u32, wp: WPARAM, lp: LPARAM) -> LRESULT {
    unsafe {
        match msg {
            WM_LBUTTONDOWN | WM_MBUTTONDOWN => {
                let (x, y) = xy(lp);
                *DRAG.lock().unwrap() = Some((msg, x, y));
                SetCapture(h);
                // Clicking a child window does not bring its parent to the front by itself.
                if let Ok(p) = GetParent(h) {
                    let _ = SetForegroundWindow(p);
                }
            }
            WM_LBUTTONUP | WM_MBUTTONUP => {
                // Ignore the release of a button that did not start the current drag.
                let down = if msg == WM_LBUTTONUP { WM_LBUTTONDOWN } else { WM_MBUTTONDOWN };
                let ours = DRAG.lock().unwrap().take_if(|d| d.0 == down).is_some();
                if ours {
                    let _ = ReleaseCapture();
                }
            }
            WM_CAPTURECHANGED => *DRAG.lock().unwrap() = None,
            WM_MOUSEMOVE => {
                let mut d = DRAG.lock().unwrap();
                if let Some((button, x0, y0)) = *d {
                    let (x, y) = xy(lp);
                    *d = Some((button, x, y));
                    drop(d);
                    let (dx, dy) = ((x - x0) as f32, (y - y0) as f32);
                    change(|s| match s.plane() {
                        Some((f, i, v)) => f.pan(Vec2::new(dx, dy), i, v),
                        None if button == WM_MBUTTONDOWN => s.cam.pan(dx, dy, s.size),
                        None => s.cam.rotate(dx, dy),
                    });
                }
            }
            WM_MOUSEWHEEL => {
                let f = 1.15f32.powf((wp.0 >> 16) as i16 as f32 / 120.0);
                let (x, y) = xy(lp);
                let mut p = POINT { x, y };
                let _ = ScreenToClient(h, &mut p);
                change(|s| match s.plane() {
                    Some((p2, i, v)) => p2.zoom_at(f, Vec2::new(p.x as f32, p.y as f32), i, v),
                    None => s.cam.zoom = (s.cam.zoom * f).clamp(0.2, 50.0),
                });
            }
            WM_SIZE => {
                let (w, hgt) = xy(lp);
                change(|s| s.size = (w as u32, hgt as u32));
            }
            WM_PAINT => {
                let _ = ValidateRect(Some(h), None);
                change(|_| {});
            }
            WM_DESTROY => std::process::exit(0),
            _ => return DefWindowProcW(h, msg, wp, lp),
        }
        LRESULT(0)
    }
}

fn main() -> anyhow::Result<()> {
    let parent: isize = std::env::args().nth(1).and_then(|a| a.parse().ok()).ok_or_else(|| anyhow::anyhow!("no parent"))?;
    unsafe {
        let _ = SetProcessDpiAwarenessContext(DPI_AWARENESS_CONTEXT_PER_MONITOR_AWARE_V2);
        let hinst: HINSTANCE = GetModuleHandleW(None)?.into();
        let class = w!("ClioViewer");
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
