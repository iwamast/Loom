//! Pages drawn by Windows itself. Illustrator files are PDF inside, as long as nobody turned that off while saving.
use anyhow::{Context, Result, anyhow, bail};
use image::{DynamicImage, RgbImage};
use std::io::{Read, Write};
use std::path::Path;
use std::process::{Command, Stdio};
use std::time::Duration;

pub struct Page {
    pub img: DynamicImage,
    /// Of the artboard, in points: Illustrator calls them pixels as well. What is cut off when printing does not count.
    pub size: [f32; 2],
    /// Which one it is, from 0, and how many there are.
    pub at: u32,
    pub pages: u32,
}

const ASK: &str = "--page";

/// The same as `page`, but in a process of its own, for which a program has to call `serve` first of all. Windows draws
/// one page after the other, and one that is given up as well: only the end of the process makes room for the next.
/// That also lets go of the file, over which Illustrator may want to save.
pub fn page_apart(path: &Path, at: u32, side: u32, gone: &dyn Fn() -> bool) -> Result<Page> {
    let mut c = Command::new(std::env::current_exe()?);
    c.arg(ASK).arg(path).args([at, side].map(|n| n.to_string()));
    let mut c = c.stdin(Stdio::piped()).stdout(Stdio::piped()).stderr(Stdio::null()).spawn()?;
    let mut out = c.stdout.take().context("no pipe")?;
    let all = std::thread::spawn(move || {
        let mut b = vec![];
        out.read_to_end(&mut b).map(|_| b)
    });
    while !all.is_finished() {
        if gone() {
            let _ = c.kill();
            let _ = c.wait();
            bail!("時間がかかりすぎるため、やめました");
        }
        std::thread::sleep(Duration::from_millis(3));
    }
    let b = all.join().map_err(|_| anyhow!("no answer"))??;
    let _ = c.wait();
    unpack(&b)
}

/// Draws the page and returns true if this process was started for that.
pub fn serve() -> bool {
    let a: Vec<_> = std::env::args_os().skip(1).collect();
    let [ask, path, at, side] = &a[..] else { return false };
    if ask != ASK {
        return false;
    }
    // Nobody waits any more when the other end is closed.
    std::thread::spawn(|| {
        let _ = std::io::stdin().read(&mut [0]);
        std::process::exit(0);
    });
    let n = |v: &std::ffi::OsStr| v.to_str().and_then(|v| v.parse().ok()).unwrap_or(0);
    let _ = std::io::stdout().write_all(&pack(page(Path::new(path), n(at), n(side).max(1))));
    true
}

/// A line of text, and the pixels after it.
fn pack(p: Result<Page>) -> Vec<u8> {
    match p {
        Ok(p) => {
            let i = p.img.into_rgb8();
            let mut b = format!("{} {} {} {} {} {}\n", p.at, p.pages, p.size[0], p.size[1], i.width(), i.height()).into_bytes();
            b.extend(i.into_raw());
            b
        }
        Err(e) => format!("!{e:#}").into_bytes(),
    }
}

fn unpack(b: &[u8]) -> Result<Page> {
    if let Some(e) = b.strip_prefix(b"!") {
        bail!("{}", String::from_utf8_lossy(e));
    }
    let end = b.iter().position(|c| *c == b'\n').context("描画の途中で終了しました")?;
    let v: Vec<f32> = std::str::from_utf8(&b[..end])?.split(' ').map(str::parse).collect::<Result<_, _>>()?;
    let [at, pages, x, y, w, h] = v[..] else { bail!("bad answer") };
    let img = RgbImage::from_raw(w as u32, h as u32, b[end + 1..].to_vec()).context("描画の途中で終了しました")?;
    Ok(Page { img: img.into(), size: [x, y], at: at as u32, pages: pages as u32 })
}

#[cfg(not(windows))]
fn page(_: &Path, _: u32, _: u32) -> Result<Page> {
    bail!("Windows でだけ表示できます")
}

/// The last one if there are not so many. `side` is the longer one in pixels.
#[cfg(windows)]
fn page(path: &Path, at: u32, side: u32) -> Result<Page> {
    use windows::Data::Pdf::{PdfDocument, PdfPageRenderOptions};
    use windows::Graphics::Imaging::BitmapEncoder;
    use windows::Storage::Streams::{DataReader, IRandomAccessStream, InMemoryRandomAccessStream};
    use windows::Win32::System::Com::{CoIncrementMTAUsage, STGM_READ, STGM_SHARE_DENY_NONE};
    use windows::Win32::System::WinRT::{BSOS_DEFAULT, CreateRandomAccessStreamOverStream};
    use windows::Win32::UI::Shell::SHCreateStreamOnFileEx;
    use windows::core::HSTRING;

    macro_rules! wait {
        ($op:expr) => {{
            let op = $op;
            // Still going on is 0. Anything else has a result, if only an error.
            while op.Status()?.0 == 0 {
                std::thread::sleep(Duration::from_millis(3));
            }
            op.GetResults()
        }};
    }
    // For every thread of this process that has not chosen anything else, and until its end.
    static COM: std::sync::Once = std::sync::Once::new();
    COM.call_once(|| drop(unsafe { CoIncrementMTAUsage() }));
    // Others may save the file meanwhile.
    let file = unsafe { SHCreateStreamOnFileEx(&HSTRING::from(path), (STGM_READ | STGM_SHARE_DENY_NONE).0, 0, false, None) }?;
    let file: IRandomAccessStream = unsafe { CreateRandomAccessStreamOverStream(&file, BSOS_DEFAULT) }?;
    let doc = wait!(PdfDocument::LoadFromStreamAsync(&file)?).context("PDF として読めません")?;
    let pages = doc.PageCount()?;
    if pages == 0 {
        bail!("ページがありません");
    }
    let at = at.min(pages - 1);
    let page = doc.GetPage(at)?;
    let size = page.Size()?;
    let long = size.Width.max(size.Height);
    if !(long > 0.0 && long.is_finite()) {
        bail!("ページの大きさがありません");
    }
    let px = |v: f32| ((v / long * side as f32).round() as u32).max(1);
    let how = PdfPageRenderOptions::new()?;
    how.SetDestinationWidth(px(size.Width))?;
    how.SetDestinationHeight(px(size.Height))?;
    how.SetIsIgnoringHighContrast(true)?;
    // Packing it only to unpack it again would take longer than drawing.
    how.SetBitmapEncoderId(BitmapEncoder::BmpEncoderId()?)?;
    let out = InMemoryRandomAccessStream::new()?;
    wait!(page.RenderWithOptionsToStreamAsync(&out, &how)?).context("ページを描けません")?;
    let n = out.Size()? as u32;
    let r = DataReader::CreateDataReader(&out.GetInputStreamAt(0)?)?;
    wait!(r.LoadAsync(n)?)?;
    let mut b = vec![0; n as usize];
    r.ReadBytes(&mut b)?;
    let img = image::load_from_memory_with_format(&b, image::ImageFormat::Bmp)?.into_rgb8();
    // Windows counts 96 of its units to an inch, and does not know of a larger scale.
    let k = 0.75 * crate::inside::scale(path);
    let boxes = page.Dimensions()?;
    let (all, trim) = (boxes.CropBox()?, boxes.TrimBox()?);
    let part = |a: f32, b: f32| if a > 0.0 && b > 0.0 && b < a { b / a } else { 1.0 };
    // Nothing that Illustrator saves is turned.
    let size = [size.Width * k * part(all.Width, trim.Width), size.Height * k * part(all.Height, trim.Height)];
    Ok(Page { img: img.into(), size, at, pages })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn pages_pass_between_processes() {
        let img = RgbImage::from_fn(3, 2, |x, y| image::Rgb([x as u8, y as u8, b'\n']));
        let b = pack(Ok(Page { img: img.clone().into(), size: [841.89, 17.0], at: 2, pages: 22 }));
        let p = unpack(&b).unwrap();
        assert_eq!((p.img.into_rgb8(), p.size, p.at, p.pages), (img, [841.89, 17.0], 2, 22));
        assert_eq!(unpack(&pack(Err(anyhow!("だめ")))).err().unwrap().to_string(), "だめ");
        for broken in [&b[..b.len() - 1], &b[..5], b"1 2\n", b""] {
            assert!(unpack(broken).is_err());
        }
    }

    #[cfg(windows)]
    #[test]
    fn draws_a_page() {
        let d = tempfile::tempdir().unwrap();
        let p = d.path().join("絵 a.ai");
        std::fs::write(&p, include_bytes!("../tests/page.ai")).unwrap();
        // Red on the left. All of it has 144 x 72 points, 4 are cut off on each side, and each stands for two.
        let page = super::page(&p, 7, 1000).unwrap();
        assert_eq!((page.img.width(), page.img.height(), page.at, page.pages), (1000, 500, 0, 1));
        assert!((page.size[0] - 272.0).abs() < 0.1 && (page.size[1] - 128.0).abs() < 0.1, "{:?}", page.size);
        let i = page.img.to_rgb8();
        assert_eq!((i.get_pixel(200, 250).0, i.get_pixel(800, 250).0), ([255, 0, 0], [255; 3]));
        // Nothing keeps the file afterwards.
        std::fs::remove_file(&p).unwrap();
        std::fs::write(&p, "no pdf").unwrap();
        assert!(super::page(&p, 0, 100).is_err());
    }
}
