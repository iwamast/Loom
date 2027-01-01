//! The icons that Windows shows for files, as Explorer does.
//!
//! One icon for each extension, asked for with a name that does not exist, so that no file is read. Only files that
//! carry an icon of their own are asked themselves. Windows can take its time, so all of it happens on other threads.
use gpui::{DevicePixels, RenderImage, SvgRenderer, SvgSize, Window, size};
use smallvec::smallvec;
use std::cell::RefCell;
use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::sync::{Arc, OnceLock, mpsc};
use windows::Win32::Foundation::SIZE;
use windows::Win32::Graphics::Gdi::{BI_RGB, BITMAP, BITMAPINFO, BITMAPINFOHEADER, DIB_RGB_COLORS, DeleteObject, GetDC, GetDIBits, GetObjectW, HBITMAP, ReleaseDC};
use windows::Win32::System::Com::{CLSCTX_INPROC_SERVER, COINIT_APARTMENTTHREADED, CoCreateInstance, CoInitializeEx, IPersistFile, STGM_READ, CoTaskMemFree};
use windows::Win32::UI::Shell::{IShellItemImageFactory, ExtractIconExW, IShellLinkW, SHCreateItemFromIDList, SHCreateItemFromParsingName, SHDefExtractIconW, SHSimpleIDListFromPath, SIIGBF_ICONONLY, ShellLink};
use windows::Win32::UI::WindowsAndMessaging::{DestroyIcon, GetIconInfo, HICON, ICONINFO};
use windows::core::{HSTRING, Interface};

/// Sizes that icons are drawn for. Between them they would be stretched, and blurred.
const SIZES: [u32; 10] = [16, 20, 24, 32, 40, 48, 64, 96, 128, 256];
/// Their icon is in the file itself.
const OWN: [&str; 7] = ["exe", "lnk", "ico", "url", "cur", "ani", "scr"];
/// Pictures that can be an icon.
pub const PICTURES: [&str; 5] = ["png", "ico", "svg", "jpg", "jpeg"];
/// Icons of single files that are kept.
const LIMIT: usize = 1500;

#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub enum Of {
    Ext(String),
    /// With a number that changes when the file does.
    File(PathBuf, u64),
    /// One of those that come with Windows, by its place in one of `STOCK`.
    Stock(&'static str, i32),
    /// An icon in a program, by its place.
    Inside(PathBuf, i32),
    /// A picture that the user chose.
    Image(PathBuf),
}

/// Files of Windows that are full of icons.
pub const STOCK: [&str; 3] = ["imageres.dll", "shell32.dll", "ddores.dll"];

type Key = (Of, u32);
/// Nothing: Windows has none.
pub type Icon = Option<Arc<RenderImage>>;
pub struct Made(Key, Icon);

pub struct Icons {
    /// Without a value while it is on its way.
    slots: RefCell<HashMap<Key, Option<Icon>>>,
    ask: [mpsc::Sender<Key>; 2],
}

/// The largest size that fits into a square of `px` device pixels.
pub fn fitting(px: f32) -> u32 {
    SIZES.into_iter().rev().find(|s| *s as f32 <= px + 0.01).unwrap_or(SIZES[0])
}

/// What to ask Windows for. `there`: its contents may be read without a download.
pub fn of(path: &Path, key: u64, there: bool) -> Of {
    let ext = path.extension().map_or(String::new(), |e| e.to_string_lossy().to_lowercase());
    if there && OWN.contains(&ext.as_str()) { Of::File(path.into(), key) } else { Of::Ext(ext) }
}

fn system(dll: &str) -> HSTRING {
    let root = std::env::var_os("SystemRoot").map_or_else(|| PathBuf::from(r"C:\Windows"), PathBuf::from);
    HSTRING::from(root.join("System32").join(dll).as_path())
}

fn count(file: &HSTRING) -> u32 {
    unsafe { ExtractIconExW(file, -1, None, None, 0) }
}

/// How many icons are in a program or a library.
pub fn count_in(file: &Path) -> u32 {
    count(&HSTRING::from(file))
}

/// The largest picture of one of them, red first.
pub fn take_from(file: &Path, i: i32) -> Option<image::RgbaImage> {
    let mut icon = from_library(&HSTRING::from(file), i, 256)?;
    icon.pixels_mut().for_each(|p| p.0.swap(0, 2));
    Some(icon)
}

/// The icon that Windows shows for a shortcut or a program, red first.
pub fn shown_for(file: &Path) -> Option<image::RgbaImage> {
    // On a thread of its own: this one may already be set up in another way.
    let file = file.to_path_buf();
    std::thread::spawn(move || {
        let _ = unsafe { CoInitializeEx(None, COINIT_APARTMENTTHREADED) };
        let mut icon = make(&(Of::File(file, 0), 256))?;
        icon.pixels_mut().for_each(|p| p.0.swap(0, 2));
        Some(icon)
    }).join().ok()?
}

/// Those shortcuts that still lead to a program. What says nothing about that is left in.
pub fn leading(links: Vec<PathBuf>) -> Vec<PathBuf> {
    std::thread::spawn(move || {
        let _ = unsafe { CoInitializeEx(None, COINIT_APARTMENTTHREADED) };
        links.into_iter().filter(|p| target(p).is_none_or(|t| t.exists())).collect()
    }).join().unwrap_or_default()
}

fn target(link: &Path) -> Option<PathBuf> {
    if !link.extension()?.eq_ignore_ascii_case("lnk") {
        return None;
    }
    let mut v = [0u16; 1024];
    unsafe {
        let l: IShellLinkW = CoCreateInstance(&ShellLink, None, CLSCTX_INPROC_SERVER).ok()?;
        l.cast::<IPersistFile>().ok()?.Load(&HSTRING::from(link), STGM_READ).ok()?;
        l.GetPath(&mut v, std::ptr::null_mut(), 0).ok()?;
    }
    let n = v.iter().position(|c| *c == 0)?;
    (n > 0).then(|| PathBuf::from(String::from_utf16_lossy(&v[..n])))
}

/// Red first. Drawings are made `px` large.
pub fn picture(p: &Path, px: u32) -> anyhow::Result<image::DynamicImage> {
    let bytes = std::fs::read(p)?;
    if !p.extension().is_some_and(|e| e.eq_ignore_ascii_case("svg")) {
        return Ok(image::load_from_memory(&bytes)?);
    }
    static SVG: OnceLock<SvgRenderer> = OnceLock::new();
    let svg = SVG.get_or_init(|| SvgRenderer::new(Arc::new(())));
    let side = DevicePixels(px as i32);
    let made = svg.render_parsed(&svg.parse_svg(&bytes)?, SvgSize::Size(size(side, side)))?;
    let n = made.size(0);
    let mut v = made.as_bytes(0).ok_or_else(|| anyhow::anyhow!("空の画像です"))?.to_vec();
    v.chunks_exact_mut(4).for_each(|p| p.swap(0, 2));
    Ok(image::RgbaImage::from_raw(n.width.0 as u32, n.height.0 as u32, v).ok_or_else(|| anyhow::anyhow!("空の画像です"))?.into())
}

/// Names of all icons in `STOCK`, as folders remember them.
pub fn stock() -> Vec<String> {
    STOCK.iter().flat_map(|dll| (0..count(&system(dll))).map(move |i| format!("dll:{dll},{i}"))).collect()
}

/// `plain`: its colours are not multiplied by the alpha.
fn pixels(b: HBITMAP, plain: bool) -> Option<image::RgbaImage> {
    let mut m = BITMAP::default();
    if unsafe { GetObjectW(b.into(), size_of::<BITMAP>() as i32, Some((&raw mut m).cast())) } == 0 {
        return None;
    }
    let (w, h) = (m.bmWidth, m.bmHeight.abs());
    let head = BITMAPINFOHEADER { biSize: size_of::<BITMAPINFOHEADER>() as u32, biWidth: w, biHeight: -h, biPlanes: 1, biBitCount: 32, biCompression: BI_RGB.0, ..Default::default() };
    let mut info = BITMAPINFO { bmiHeader: head, ..Default::default() };
    let mut v = vec![0u8; w as usize * h as usize * 4];
    let n = unsafe {
        let dc = GetDC(None);
        let n = GetDIBits(dc, b, 0, h as u32, Some(v.as_mut_ptr().cast()), &mut info, DIB_RGB_COLORS);
        ReleaseDC(None, dc);
        n
    };
    if n == 0 {
        return None;
    }
    // Windows gives colours that are multiplied by the alpha already, GPUI wants them plain. Both have blue first.
    if v.chunks(4).all(|p| p[3] == 0) {
        v.chunks_mut(4).for_each(|p| p[3] = 255);
    } else if !plain && v.chunks(4).all(|p| p[..3].iter().all(|c| *c <= p[3])) {
        for p in v.chunks_mut(4).filter(|p| p[3] > 0) {
            let a = p[3] as u32;
            p[..3].iter_mut().for_each(|c| *c = ((*c as u32 * 255 + a / 2) / a) as u8);
        }
    }
    image::RgbaImage::from_raw(w as u32, h as u32, v)
}

fn from_library(file: &HSTRING, i: i32, px: u32) -> Option<image::RgbaImage> {
    unsafe {
        let mut icon = HICON::default();
        // Both sizes are asked for in one number; only the large one is wanted.
        if SHDefExtractIconW(file, i, 0, Some(&mut icon), None, px).is_err() || icon.is_invalid() {
            return None;
        }
        let mut info = ICONINFO::default();
        let r = GetIconInfo(icon, &mut info);
        let _ = DestroyIcon(icon);
        r.ok()?;
        let mut out = pixels(info.hbmColor, true);
        // An old one says in a second picture what is seen through.
        if let Some(i) = out.as_mut().filter(|i| i.pixels().all(|p| p.0[3] == 255)) {
            if let Some(m) = pixels(info.hbmMask, true).filter(|m| m.dimensions() == i.dimensions()) {
                i.pixels_mut().zip(m.pixels()).filter(|(_, m)| m.0[0] > 127).for_each(|(p, _)| p.0 = [0; 4]);
            }
        }
        for b in [info.hbmColor, info.hbmMask] {
            let _ = DeleteObject(b.into());
        }
        // Windows has some that show nothing at all. A folder must not vanish behind one.
        out.filter(|i| i.pixels().any(|p| p.0[3] > 0))
    }
}

/// In the middle of a square.
fn from_image(p: &Path, px: u32) -> Option<image::RgbaImage> {
    let i = picture(p, px).ok()?.resize(px, px, image::imageops::FilterType::Lanczos3).to_rgba8();
    let mut out = image::RgbaImage::new(px, px);
    image::imageops::replace(&mut out, &i, ((px - i.width()) / 2) as i64, ((px - i.height()) / 2) as i64);
    out.pixels_mut().for_each(|p| p.0.swap(0, 2));
    Some(out)
}

fn make((of, px): &Key) -> Option<image::RgbaImage> {
    unsafe {
        let item: IShellItemImageFactory = match of {
            Of::Stock(dll, i) => return from_library(&system(dll), *i, *px),
            Of::Inside(p, i) => return from_library(&HSTRING::from(p.as_path()), *i, *px),
            Of::Image(p) => return from_image(p, *px),
            Of::File(p, _) => SHCreateItemFromParsingName(&HSTRING::from(p.as_path()), None).ok()?,
            Of::Ext(e) => {
                let id = SHSimpleIDListFromPath(&HSTRING::from(if e.is_empty() { r"C:\cliotheca-icon\file".to_string() } else { format!(r"C:\cliotheca-icon\file.{e}") }));
                if id.is_null() {
                    return None;
                }
                let item = SHCreateItemFromIDList(id);
                CoTaskMemFree(Some(id as *const _));
                item.ok()?
            }
        };
        let b = item.GetImage(SIZE { cx: *px as i32, cy: *px as i32 }, SIIGBF_ICONONLY).ok()?;
        let r = pixels(b, false);
        let _ = DeleteObject(b.into());
        r
    }
}

impl Icons {
    pub fn new(done: impl Fn(Made) + Send + Clone + 'static) -> Self {
        // A short cut to a drive that does not answer must not hold up the others.
        let ask = [(); 2].map(|_| {
            let (tx, rx) = mpsc::channel::<Key>();
            let done = done.clone();
            std::thread::spawn(move || {
                let _ = unsafe { CoInitializeEx(None, COINIT_APARTMENTTHREADED) };
                for k in rx {
                    let i = make(&k).map(|i| Arc::new(RenderImage::new(smallvec![image::Frame::new(i)])));
                    done(Made(k, i));
                }
            });
            tx
        });
        Self { slots: RefCell::default(), ask }
    }

    /// Nothing while it is on its way.
    pub fn get(&self, of: Of, px: u32) -> Option<Icon> {
        let key = (of, px);
        if let Some(i) = self.slots.borrow().get(&key) {
            return i.clone();
        }
        let _ = self.ask[matches!(key.0, Of::File(..)) as usize].send(key.clone());
        self.slots.borrow_mut().insert(key, None);
        None
    }

    pub fn insert(&mut self, Made(k, i): Made) {
        self.slots.borrow_mut().insert(k, Some(i));
    }

    pub fn waiting(&self) -> bool {
        self.slots.borrow().values().any(Option::is_none)
    }

    /// Forgets icons of single files when there are too many.
    pub fn trim(&mut self, window: &mut Window) {
        let slots = self.slots.get_mut();
        if slots.len() > LIMIT {
            let own: Vec<_> = slots.iter().filter(|(k, i)| matches!(k.0, Of::File(..)) && i.is_some()).map(|x| x.0.clone()).collect();
            for i in own.iter().filter_map(|k| slots.remove(k)?.flatten()) {
                let _ = window.drop_image(i);
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn icons_of_windows() {
        assert_eq!([15.0, 18.0, 27.0, 14.4, 400.0].map(fitting), [16, 16, 24, 16, 256]);
        assert_eq!(of(Path::new(r"C:\a\B.PNG"), 1, true), Of::Ext("png".into()));
        assert_eq!(of(Path::new(r"C:\a\x.exe"), 1, false), Of::Ext("exe".into()));
        let _ = unsafe { CoInitializeEx(None, COINIT_APARTMENTTHREADED) };
        let own = |e: &str| make(&(Of::Ext(e.into()), 24)).unwrap();
        let (txt, none) = (own("txt"), own("no-such-extension"));
        assert_eq!((txt.width(), txt.height()), (24, 24));
        assert!(txt.pixels().any(|p| p.0[3] == 255) && txt.pixels().any(|p| p.0[3] == 0) && txt != none);
        let exe = std::env::current_exe().unwrap();
        assert!(make(&(of(&exe, 0, true), 16)).is_some());
        let all = stock();
        assert!(all.len() > 100 && all.iter().any(|i| i == "dll:shell32.dll,3"), "{}", all.len());
        let folder = make(&(Of::Stock("shell32.dll", 3), 48)).unwrap();
        assert!(folder.dimensions() == (48, 48) && folder.get_pixel(0, 0).0[3] == 0 && folder.get_pixel(24, 28).0[3] == 255);
        // The first one of this file is empty.
        assert!(make(&(Of::Stock("imageres.dll", 0), 48)).is_none() && make(&(Of::Stock("imageres.dll", 2), 48)).is_some());
        let program = PathBuf::from(std::env::var_os("SystemRoot").unwrap()).join("explorer.exe");
        let icon = take_from(&program, 0).unwrap();
        assert!(count_in(&program) > 0 && icon.dimensions() == (256, 256) && icon.pixels().any(|p| p.0[3] == 0));
        assert!(count_in(Path::new("none.exe")) == 0 && take_from(Path::new("none.exe"), 0).is_none());
        assert!(make(&(Of::Stock("shell32.dll", 99999), 48)).is_none() && make(&(Of::Image("none.png".into()), 48)).is_none());
    }

    /// `CLIO_ICONS=folder cargo test shellicon -- --ignored`: writes some to look at.
    #[test]
    #[ignore]
    fn sheet() {
        let _ = unsafe { CoInitializeEx(None, COINIT_APARTMENTTHREADED) };
        let mut out = image::RgbaImage::from_pixel(14 * 40, 4 * 40, image::Rgba([0x1e, 0x1e, 0x1e, 255]));
        for (y, px) in [16, 20, 24, 32].into_iter().enumerate() {
            for (x, e) in ["png", "fbx", "py", "exr", "obj", "hip", "hda", "sbsar", "pur", "ma", "zip", "txt", "glb", ""].into_iter().enumerate() {
                let t = std::time::Instant::now();
                if let Some(mut i) = make(&(Of::Ext(e.into()), px)) {
                    i.pixels_mut().for_each(|p| p.0.swap(0, 2));
                    image::imageops::overlay(&mut out, &i, x as i64 * 40 + 4, y as i64 * 40 + 4);
                }
                println!("{e} {px}: {:.1} ms", t.elapsed().as_secs_f64() * 1e3);
            }
        }
        out.save(PathBuf::from(std::env::var("CLIO_ICONS").unwrap()).join("icons.png")).unwrap();
    }
}
