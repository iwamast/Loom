//! Pages drawn by Windows itself. Illustrator files are PDF inside, as long as nobody turned that off while saving.
use anyhow::Result;
use image::DynamicImage;
use std::path::Path;

pub struct Page {
    pub img: DynamicImage,
    /// In points, of which an inch has 72. Illustrator calls them pixels as well.
    pub size: [f32; 2],
    /// Which one it is, from 0, and how many there are.
    pub at: u32,
    pub pages: u32,
}

#[cfg(not(windows))]
pub fn page(_: &Path, _: u32, _: u32, _: &dyn Fn() -> bool) -> Result<Page> {
    anyhow::bail!("Windows でだけ表示できます")
}

/// The last one if there are not so many. `side` is the longer one in pixels. Files of gigabytes take many seconds: `gone` says that nobody waits any more.
#[cfg(windows)]
pub fn page(path: &Path, at: u32, side: u32, gone: &dyn Fn() -> bool) -> Result<Page> {
    use anyhow::{Context, bail};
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
                if gone() {
                    let _ = op.Cancel();
                    bail!("given up");
                }
                std::thread::sleep(std::time::Duration::from_millis(3));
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
    // Windows counts 96 of its units to an inch.
    Ok(Page { img: img.into(), size: [size.Width * 0.75, size.Height * 0.75], at, pages })
}

#[cfg(all(test, windows))]
mod tests {
    /// A page of 144 x 72 points, red on the left.
    fn simple() -> Vec<u8> {
        let draw = "1 0 0 rg 0 0 72 72 re f";
        let all = [
            "<</Type/Catalog/Pages 2 0 R>>".to_string(),
            "<</Type/Pages/Kids[3 0 R]/Count 1>>".into(),
            "<</Type/Page/Parent 2 0 R/MediaBox[0 0 144 72]/Contents 4 0 R/Resources<<>>>>".into(),
            format!("<</Length {}>>stream\n{draw}\nendstream", draw.len()),
        ];
        let (mut s, mut at) = ("%PDF-1.4\n".to_string(), vec![]);
        for (i, o) in all.iter().enumerate() {
            at.push(s.len());
            s += &format!("{} 0 obj\n{o}\nendobj\n", i + 1);
        }
        let x = s.len();
        s += "xref\n0 5\n0000000000 65535 f \n";
        at.iter().for_each(|a| s += &format!("{a:010} 00000 n \n"));
        s += &format!("trailer<</Size 5/Root 1 0 R>>\nstartxref\n{x}\n%%EOF");
        s.into_bytes()
    }

    #[test]
    fn draws_the_first_page() {
        let d = tempfile::tempdir().unwrap();
        let p = d.path().join("絵 a.ai");
        std::fs::write(&p, simple()).unwrap();
        let page = super::page(&p, 7, 1000, &|| false).unwrap();
        assert_eq!((page.img.width(), page.img.height(), page.at, page.pages), (1000, 500, 0, 1));
        assert!((page.size[0] - 144.0).abs() < 0.1 && (page.size[1] - 72.0).abs() < 0.1, "{:?}", page.size);
        let i = page.img.to_rgb8();
        assert_eq!((i.get_pixel(200, 250).0, i.get_pixel(800, 250).0), ([255, 0, 0], [255; 3]));
        // Nothing keeps the file afterwards.
        std::fs::remove_file(&p).unwrap();
        std::fs::write(&p, "no pdf").unwrap();
        assert!(super::page(&p, 0, 100, &|| false).is_err());
    }
}
