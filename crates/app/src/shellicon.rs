//! The icons that Windows shows for files, as Explorer does.
//!
//! One icon for each extension, asked for with a name that does not exist, so that no file is read. Only files that
//! carry an icon of their own are asked themselves. Windows can take its time, so all of it happens on other threads.
use gpui::{RenderImage, Window};
use smallvec::smallvec;
use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::sync::{Arc, mpsc};
use windows::Win32::Foundation::SIZE;
use windows::Win32::Graphics::Gdi::{BI_RGB, BITMAP, BITMAPINFO, BITMAPINFOHEADER, DIB_RGB_COLORS, DeleteObject, GetDC, GetDIBits, GetObjectW, HBITMAP, ReleaseDC};
use windows::Win32::System::Com::{COINIT_APARTMENTTHREADED, CoInitializeEx, CoTaskMemFree};
use windows::Win32::UI::Shell::{IShellItemImageFactory, SHCreateItemFromIDList, SHCreateItemFromParsingName, SHSimpleIDListFromPath, SIIGBF_ICONONLY};
use windows::core::HSTRING;

/// Sizes that icons are drawn for. Between them they would be stretched, and blurred.
const SIZES: [u32; 10] = [16, 20, 24, 32, 40, 48, 64, 96, 128, 256];
/// Their icon is in the file itself.
const OWN: [&str; 7] = ["exe", "lnk", "ico", "url", "cur", "ani", "scr"];
/// Icons of single files that are kept.
const LIMIT: usize = 1500;

#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub enum Of {
    Ext(String),
    /// With a number that changes when the file does.
    File(PathBuf, u64),
}

type Key = (Of, u32);
/// Nothing: Windows has none.
pub type Icon = Option<Arc<RenderImage>>;
pub struct Made(Key, Icon);

pub struct Icons {
    /// Without a value while it is on its way.
    slots: HashMap<Key, Option<Icon>>,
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

fn pixels(b: HBITMAP) -> Option<image::RgbaImage> {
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
    } else if v.chunks(4).all(|p| p[..3].iter().all(|c| *c <= p[3])) {
        for p in v.chunks_mut(4).filter(|p| p[3] > 0) {
            let a = p[3] as u32;
            p[..3].iter_mut().for_each(|c| *c = ((*c as u32 * 255 + a / 2) / a) as u8);
        }
    }
    image::RgbaImage::from_raw(w as u32, h as u32, v)
}

fn make((of, px): &Key) -> Option<image::RgbaImage> {
    unsafe {
        let item: IShellItemImageFactory = match of {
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
        let r = pixels(b);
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
        Self { slots: HashMap::new(), ask }
    }

    /// Nothing while it is on its way.
    pub fn get(&mut self, of: Of, px: u32) -> Option<Icon> {
        let key = (of, px);
        if let Some(i) = self.slots.get(&key) {
            return i.clone();
        }
        let _ = self.ask[matches!(key.0, Of::File(..)) as usize].send(key.clone());
        self.slots.insert(key, None);
        None
    }

    pub fn insert(&mut self, Made(k, i): Made) {
        self.slots.insert(k, Some(i));
    }

    pub fn waiting(&self) -> bool {
        self.slots.values().any(Option::is_none)
    }

    /// Forgets icons of single files when there are too many.
    pub fn trim(&mut self, window: &mut Window) {
        if self.slots.len() > LIMIT {
            let own: Vec<_> = self.slots.iter().filter(|(k, i)| matches!(k.0, Of::File(..)) && i.is_some()).map(|x| x.0.clone()).collect();
            for i in own.iter().filter_map(|k| self.slots.remove(k)?.flatten()) {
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
