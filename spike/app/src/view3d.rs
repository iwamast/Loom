//! wgpu viewport in a raw Win32 window, usable three ways:
//! child of the GPUI window, owned borderless popup, or a normal top-level viewer.
//! The window lives on the GPUI thread; drawing happens on its own thread.
use raw_window_handle::{RawWindowHandle, Win32WindowHandle, WindowsDisplayHandle};
use spike_core::render::{Camera, Gpu, GpuMesh};
use std::num::NonZeroIsize;
use std::sync::{Arc, Condvar, Mutex, Once};
use std::time::Instant;
use windows::Win32::Foundation::*;
use windows::Win32::Graphics::Gdi::ValidateRect;
use windows::Win32::System::LibraryLoader::GetModuleHandleW;
use windows::Win32::UI::Input::KeyboardAndMouse::{ReleaseCapture, SetCapture, VK_ESCAPE, VK_RETURN};
use windows::Win32::UI::WindowsAndMessaging::*;
use windows::core::{PCWSTR, w};

#[derive(Clone, Copy, PartialEq, Debug)]
pub enum Kind {
    Child,
    Popup,
    TopLevel,
}

#[derive(Default)]
struct State {
    cam: Camera,
    size: (u32, u32),
    mesh: Option<Arc<GpuMesh>>,
    dirty: bool,
    quit: bool,
    input_at: Option<Instant>,
}

#[derive(Default, Clone)]
pub struct Stats {
    /// input message -> Present() returned, ms
    pub present: Vec<f64>,
    /// input message -> GPU finished the frame, ms
    pub gpu_done: Vec<f64>,
    pub frames: usize,
    pub first_frame: Option<f64>,
    pub errors: Vec<String>,
}

pub struct Shared {
    state: Mutex<State>,
    cv: Condvar,
    pub stats: Mutex<Stats>,
    created: Instant,
}

impl Shared {
    fn change(&self, f: impl FnOnce(&mut State)) {
        let mut s = self.state.lock().unwrap();
        f(&mut s);
        s.dirty = true;
        self.cv.notify_one();
    }
    pub fn set_mesh(&self, m: Arc<GpuMesh>) {
        self.change(|s| s.mesh = Some(m));
    }
    pub fn camera(&self) -> Camera {
        self.state.lock().unwrap().cam
    }
    pub fn set_camera(&self, c: Camera) {
        self.change(|s| s.cam = c);
    }
}

#[derive(Clone, Copy, PartialEq)]
enum Drag {
    Rotate,
    Pan,
}

type KeyFn = Box<dyn Fn(u16)>;

struct WinData {
    shared: Arc<Shared>,
    kind: Kind,
    drag: Option<(Drag, i32, i32)>,
    on_key: KeyFn,
    thread: Option<std::thread::JoinHandle<()>>,
}

pub struct View3d {
    pub hwnd: HWND,
    pub shared: Arc<Shared>,
}

const CLASS: PCWSTR = w!("ClioSpikeView3d");

impl View3d {
    pub fn new(gpu: Arc<Gpu>, kind: Kind, parent: Option<HWND>, r: RECT, on_key: KeyFn) -> windows::core::Result<Self> {
        static REG: Once = Once::new();
        let hinst: HINSTANCE = unsafe { GetModuleHandleW(None)? }.into();
        REG.call_once(|| unsafe {
            RegisterClassExW(&WNDCLASSEXW {
                cbSize: size_of::<WNDCLASSEXW>() as u32,
                lpfnWndProc: Some(wndproc),
                hInstance: hinst,
                hCursor: LoadCursorW(None, IDC_ARROW).unwrap_or_default(),
                lpszClassName: CLASS,
                ..Default::default()
            });
        });
        let (ex, style) = match kind {
            Kind::Child => (WINDOW_EX_STYLE(0), WS_CHILD | WS_VISIBLE | WS_CLIPSIBLINGS),
            Kind::Popup => (WS_EX_TOOLWINDOW | WS_EX_NOACTIVATE, WS_POPUP),
            Kind::TopLevel => (WINDOW_EX_STYLE(0), WS_OVERLAPPEDWINDOW),
        };
        let shared = Arc::new(Shared {
            state: Default::default(),
            cv: Condvar::new(),
            stats: Default::default(),
            created: Instant::now(),
        });
        unsafe {
            let hwnd = CreateWindowExW(
                ex, CLASS, w!("Cliotheca spike: 3D viewer"), style,
                r.left, r.top, r.right - r.left, r.bottom - r.top, parent, None, Some(hinst), None,
            )?;
            let mut c = RECT::default();
            GetClientRect(hwnd, &mut c)?;
            shared.change(|s| s.size = (c.right as u32, c.bottom as u32));
            let (raw, sh) = (hwnd.0 as isize, shared.clone());
            let thread = std::thread::spawn(move || render_loop(gpu, raw, sh));
            let data = Box::new(WinData { shared: shared.clone(), kind, drag: None, on_key, thread: Some(thread) });
            SetWindowLongPtrW(hwnd, GWLP_USERDATA, Box::into_raw(data) as isize);
            match kind {
                Kind::Popup => { let _ = ShowWindow(hwnd, SW_SHOWNOACTIVATE); }
                Kind::TopLevel => { let _ = ShowWindow(hwnd, SW_SHOWNORMAL); }
                Kind::Child => {}
            }
            Ok(Self { hwnd, shared })
        }
    }
}

fn xy(l: LPARAM) -> (i32, i32) {
    ((l.0 & 0xffff) as i16 as i32, ((l.0 >> 16) & 0xffff) as i16 as i32)
}

extern "system" fn wndproc(h: HWND, msg: u32, wp: WPARAM, lp: LPARAM) -> LRESULT {
    unsafe {
        let p = GetWindowLongPtrW(h, GWLP_USERDATA) as *mut WinData;
        if p.is_null() {
            return DefWindowProcW(h, msg, wp, lp);
        }
        match msg {
            WM_LBUTTONDOWN | WM_MBUTTONDOWN => {
                let (x, y) = xy(lp);
                let kind = if msg == WM_MBUTTONDOWN { Drag::Pan } else { Drag::Rotate };
                (*p).drag = Some((kind, x, y));
                SetCapture(h);
            }
            WM_LBUTTONUP | WM_MBUTTONUP => {
                // Ignore the release of a button that did not start the current drag.
                let kind = if msg == WM_MBUTTONUP { Drag::Pan } else { Drag::Rotate };
                if (*p).drag.is_some_and(|d| d.0 == kind) {
                    (*p).drag = None;
                    let _ = ReleaseCapture();
                }
            }
            WM_CAPTURECHANGED => (*p).drag = None,
            WM_MOUSEMOVE => {
                let at = Instant::now();
                if let Some((kind, x0, y0)) = (*p).drag {
                    let (x, y) = xy(lp);
                    (*p).drag = Some((kind, x, y));
                    (*p).shared.change(|s| {
                        let (dx, dy) = ((x - x0) as f32, (y - y0) as f32);
                        match kind {
                            Drag::Rotate => {
                                s.cam.yaw -= dx * 0.01;
                                s.cam.pitch = (s.cam.pitch + dy * 0.01).clamp(-1.5, 1.5);
                            }
                            Drag::Pan => s.cam.pan(dx, dy, s.size),
                        }
                        s.input_at.get_or_insert(at);
                    });
                }
            }
            WM_MOUSEWHEEL => {
                let at = Instant::now();
                let d = (wp.0 >> 16) as i16 as f32 / 120.0;
                (*p).shared.change(|s| {
                    s.cam.zoom = (s.cam.zoom * 1.15f32.powf(d)).clamp(0.2, 20.0);
                    s.input_at.get_or_insert(at);
                });
            }
            WM_SIZE => {
                let (w, hgt) = xy(lp);
                (*p).shared.change(|s| s.size = (w as u32, hgt as u32));
            }
            WM_MOUSEACTIVATE if (*p).kind != Kind::TopLevel => return LRESULT(MA_NOACTIVATE as isize),
            WM_KEYDOWN => {
                let k = wp.0 as u16;
                if k == VK_ESCAPE.0 && (*p).kind == Kind::TopLevel {
                    let _ = DestroyWindow(h);
                } else if k == VK_RETURN.0 || k == VK_ESCAPE.0 {
                    ((*p).on_key)(k);
                }
            }
            WM_ERASEBKGND => return LRESULT(1),
            WM_PAINT => {
                let _ = ValidateRect(Some(h), None);
                (*p).shared.change(|_| {});
            }
            WM_DESTROY => {
                SetWindowLongPtrW(h, GWLP_USERDATA, 0);
                let mut d = Box::from_raw(p);
                d.shared.change(|s| s.quit = true);
                // The surface must be dropped before the HWND goes away.
                if let Some(t) = d.thread.take() {
                    let _ = t.join();
                }
            }
            _ => return DefWindowProcW(h, msg, wp, lp),
        }
        LRESULT(0)
    }
}

fn render_loop(gpu: Arc<Gpu>, hwnd: isize, sh: Arc<Shared>) {
    let target = wgpu::SurfaceTargetUnsafe::RawHandle {
        raw_display_handle: Some(WindowsDisplayHandle::new().into()),
        raw_window_handle: RawWindowHandle::Win32(Win32WindowHandle::new(NonZeroIsize::new(hwnd).unwrap())),
    };
    // Safety: WM_DESTROY joins this thread, so the HWND outlives the surface.
    let surface = match unsafe { gpu.instance.create_surface_unsafe(target) } {
        Ok(s) => s,
        Err(e) => return sh.stats.lock().unwrap().errors.push(format!("{e:?}")),
    };
    let caps = surface.get_capabilities(&gpu.adapter);
    let format = caps.formats.iter().copied().find(|f| *f == f.add_srgb_suffix()).unwrap_or(caps.formats[0]);
    let mode = [wgpu::PresentMode::Mailbox, wgpu::PresentMode::Fifo]
        .into_iter()
        .find(|m| caps.present_modes.contains(m))
        .unwrap();
    let mut targets = None;
    loop {
        let (cam, size, mesh, input_at) = {
            let mut s = sh.state.lock().unwrap();
            while !s.dirty && !s.quit {
                s = sh.cv.wait(s).unwrap();
            }
            if s.quit {
                return;
            }
            s.dirty = false;
            (s.cam, s.size, s.mesh.clone(), s.input_at.take())
        };
        if size.0 == 0 || size.1 == 0 {
            continue;
        }
        if targets.as_ref().is_none_or(|t: &spike_core::render::Targets| t.size != size) {
            let mut c = surface.get_default_config(&gpu.adapter, size.0, size.1).unwrap();
            c.format = format;
            c.present_mode = mode;
            c.desired_maximum_frame_latency = 1;
            surface.configure(&gpu.device, &c);
            targets = Some(gpu.targets(size.0, size.1, format));
        }
        use wgpu::CurrentSurfaceTexture as C;
        let tex = match surface.get_current_texture() {
            C::Success(t) | C::Suboptimal(t) => t,
            other => {
                let mut s = sh.stats.lock().unwrap();
                if s.errors.len() < 20 {
                    s.errors.push(format!("{other:?}"));
                }
                targets = None; // reconfigure
                if !matches!(other, C::Occluded) {
                    drop(s);
                    sh.change(|_| {});
                }
                continue;
            }
        };
        let view = tex.texture.create_view(&Default::default());
        let enc = gpu.draw(&view, format, targets.as_ref().unwrap(), mesh.as_deref(), cam);
        gpu.queue.submit([enc.finish()]);
        gpu.queue.present(tex);
        let t_present = Instant::now();
        let _ = gpu.device.poll(wgpu::PollType::wait_indefinitely());
        let mut s = sh.stats.lock().unwrap();
        s.frames += 1;
        if mesh.is_some() && s.first_frame.is_none() {
            s.first_frame = Some(sh.created.elapsed().as_secs_f64() * 1e3);
        }
        if let Some(at) = input_at {
            s.present.push((t_present - at).as_secs_f64() * 1e3);
            s.gpu_done.push(at.elapsed().as_secs_f64() * 1e3);
        }
    }
}
