//! spike-bench scan|gen|tex|mesh|thumbs10k <args>
use anyhow::{Context, Result, bail};
use rayon::prelude::*;
use spike_core::{mesh, render, scan, tex};
use std::collections::BTreeMap;
use std::path::{Path, PathBuf};
use std::time::Instant;

fn ms(t: Instant) -> f64 {
    t.elapsed().as_secs_f64() * 1e3
}
fn ext(p: &Path) -> String {
    p.extension().and_then(|e| e.to_str()).unwrap_or("").to_ascii_lowercase()
}
fn peak_mb() -> f64 {
    use windows::Win32::System::{ProcessStatus::*, Threading::GetCurrentProcess};
    let mut c = PROCESS_MEMORY_COUNTERS::default();
    unsafe { GetProcessMemoryInfo(GetCurrentProcess(), &mut c, size_of_val(&c) as u32).unwrap() };
    c.PeakWorkingSetSize as f64 / 1048576.0
}
fn stats(v: &mut [f64]) -> String {
    v.sort_by(f64::total_cmp);
    let q = |p: f64| v[((v.len() - 1) as f64 * p) as usize];
    format!("n={} p50={:.1} p95={:.1} max={:.1}", v.len(), q(0.5), q(0.95), q(1.0))
}
fn is_tex(p: &Path) -> bool {
    matches!(ext(p).as_str(), "jpg" | "jpeg" | "png" | "tga" | "tif" | "tiff" | "exr" | "hdr")
}
fn files(root: &Path, f: impl Fn(&Path) -> bool) -> Vec<PathBuf> {
    let mut v: Vec<_> = scan::scan_serial(root).into_iter().map(|e| e.path).filter(|p| f(p)).collect();
    v.sort();
    v
}

fn main() -> Result<()> {
    let a: Vec<String> = std::env::args().collect();
    let p = |i: usize| a.get(i).map(PathBuf::from).context("missing argument");
    match a.get(1).map(String::as_str) {
        Some("scan") => cmd_scan(&p(2)?),
        Some("gen") => cmd_gen(&p(2)?, &p(3)?),
        Some("tex") => cmd_tex(&p(2)?, &p(3)?, a.get(4).map_or(Ok(0), |s| s.parse())?),
        Some("mesh") => cmd_mesh(&p(2)?, &p(3)?),
        Some("thumbs10k") => cmd_thumbs(&p(2)?, &p(3)?),
        Some("sheet") => cmd_sheet(&p(2)?, &p(3)?, &a[4..]),
        _ => bail!("usage: spike-bench scan|gen|tex|mesh|thumbs10k|sheet"),
    }
}

fn cmd_scan(root: &Path) -> Result<()> {
    for (name, f) in [
        ("serial", scan::scan_serial as fn(&Path) -> Vec<scan::Entry>),
        ("jwalk", scan::scan_parallel),
    ] {
        let mut t_all = vec![];
        let mut n = 0;
        let mut bytes = 0;
        let mut first = 0.0;
        for i in 0..100 {
            let t = Instant::now();
            let r = f(root);
            let d = ms(t);
            if i == 0 { first = d }
            t_all.push(d);
            n = r.len();
            bytes = r.iter().map(|e| e.size).sum::<u64>();
        }
        println!("{name}: files={n} MB={} first={first:.2}ms {}", bytes >> 20, stats(&mut t_all));
    }
    Ok(())
}

/// 8K test images made by tiling a real 2K 16-bit texture 4x4 (keeps real noise/entropy).
fn cmd_gen(src: &Path, out: &Path) -> Result<()> {
    use image::{ImageBuffer, Rgb};
    std::fs::create_dir_all(out)?;
    let s = tex::decode(src)?.to_rgb16();
    let (w, h) = (s.width() * 4, s.height() * 4);
    let i16 = ImageBuffer::<Rgb<u16>, _>::from_fn(w, h, |x, y| *s.get_pixel(x % s.width(), y % s.height()));
    let i8 = ImageBuffer::<Rgb<u8>, _>::from_fn(w, h, |x, y| Rgb(i16.get_pixel(x, y).0.map(|v| (v >> 8) as u8)));
    let lin = |v: u16| {
        let v = v as f32 / 65535.0;
        (if v <= 0.04045 { v / 12.92 } else { ((v + 0.055) / 1.055).powf(2.4) }) * 4.0
    };
    let f32s = ImageBuffer::<Rgb<f32>, _>::from_fn(w, h, |x, y| Rgb(i16.get_pixel(x, y).0.map(lin)));
    println!("source {}x{} -> {w}x{h}", s.width(), s.height());
    i8.save(out.join("8k_8bit.jpg"))?;
    i8.save(out.join("8k_8bit.png"))?;
    i8.save(out.join("8k_8bit.tga"))?;
    i16.save(out.join("8k_16bit.png"))?;
    f32s.save(out.join("8k_rgbe.hdr"))?;
    // TIFF: the variants Photoshop / Substance / Houdini commonly write.
    use tiff::encoder::{Compression, Predictor, TiffEncoder, colortype};
    let tf = |name: &str, c: Compression, p: Predictor| -> Result<TiffEncoder<_>> {
        let f = std::io::BufWriter::new(std::fs::File::create(out.join(name))?);
        Ok(TiffEncoder::new(f)?.with_compression(c).with_predictor(p))
    };
    tf("8k_16bit_none.tif", Compression::Uncompressed, Predictor::None)?.write_image::<colortype::RGB16>(w, h, &i16)?;
    tf("8k_16bit_lzw.tif", Compression::Lzw, Predictor::Horizontal)?.write_image::<colortype::RGB16>(w, h, &i16)?;
    tf("8k_32f_zip.tif", Compression::Deflate(Default::default()), Predictor::None)?.write_image::<colortype::RGB32Float>(w, h, &f32s)?;
    // EXR half with the usual compressions, plus DWAA to see whether it is supported.
    {
    use exr::prelude::*;
    for (name, c) in [("zip", Compression_::ZIP16), ("piz", Compression_::PIZ), ("dwaa", Compression_::DWAA(None))] {
        let px = |p: Vec2<usize>| {
            let q = f32s.get_pixel(p.x() as u32, p.y() as u32).0;
            (f16::from_f32(q[0]), f16::from_f32(q[1]), f16::from_f32(q[2]))
        };
        let enc = Encoding { compression: c, ..Encoding::FAST_LOSSLESS };
        let layer = Layer::new((w as usize, h as usize), LayerAttributes::named(""), enc, SpecificChannels::rgb(px));
        let r = Image::from_layer(layer).write().to_file(out.join(format!("8k_half_{name}.exr")));
        println!("write exr {name}: {:?}", r.err().map(|e| e.to_string()));
    }
    }
    Ok(())
}
use exr::compression::Compression as Compression_;

fn cmd_tex(root: &Path, out: &Path, threads: usize) -> Result<()> {
    std::fs::create_dir_all(out)?;
    let list = files(root, is_tex);
    let pool = rayon::ThreadPoolBuilder::new().num_threads(threads).build()?;
    let t = Instant::now();
    let res: Vec<_> = pool.install(|| {
        list.par_iter()
            .map(|p| {
                let t = Instant::now();
                let r = tex::thumbnail(p, 256).and_then(|th| {
                    let name = p.strip_prefix(root).unwrap().to_string_lossy().replace(['\\', '/'], "__");
                    th.image.save(out.join(format!("{name}.png")))?;
                    Ok(th)
                });
                (p, r, ms(t))
            })
            .collect()
    });
    let wall = ms(t);
    let mut groups: BTreeMap<String, Vec<f64>> = BTreeMap::new();
    let mut fail = 0;
    for (p, r, total) in &res {
        match r {
            Ok(th) => {
                groups.entry(format!("{:<5}{:>5}x{:<5} {}", ext(p), th.src_w, th.src_h, th.color)).or_default().push(*total);
                if list.len() <= 30 {
                    println!(
                        "{:<44} {}x{} {:<8} decode {:>7.0}ms resize {:>5.0}ms total {:>7.0}ms",
                        p.file_name().unwrap().to_string_lossy(), th.src_w, th.src_h, th.color, th.decode_ms, th.resize_ms, total
                    );
                }
            }
            Err(e) => {
                fail += 1;
                println!("FAIL {}: {e:#}", p.display());
            }
        }
    }
    for (k, mut v) in groups {
        println!("{k:<30} {}", stats(&mut v));
    }
    println!("TOTAL files={} ok={} fail={fail} threads={} wall={wall:.0}ms peak_ws={:.0}MB", list.len(), list.len() - fail, pool.current_num_threads(), peak_mb());
    Ok(())
}

fn cmd_mesh(root: &Path, out: &Path) -> Result<()> {
    std::fs::create_dir_all(out)?;
    let list = files(root, |p| matches!(ext(p).as_str(), "fbx" | "obj"));
    let t = Instant::now();
    let gpu = render::Gpu::new()?;
    println!("gpu init {:.0}ms  {}", ms(t), gpu.adapter.get_info().name);
    let t = Instant::now();
    // Loading is parallel, rendering is submitted from the worker threads too.
    let res: Vec<_> = list
        .par_iter()
        .map(|p| {
            let t = Instant::now();
            let r = (|| {
                let m = mesh::load(p)?;
                let load = ms(t);
                let t = Instant::now();
                let g = gpu.upload(&m)?;
                let px = gpu.render_offscreen(&g, 256, Default::default())?;
                let draw = ms(t);
                let name = p.strip_prefix(root).unwrap().to_string_lossy().replace(['\\', '/'], "__");
                image::save_buffer(out.join(format!("{name}.png")), &px, 256, 256, image::ColorType::Rgba8)?;
                anyhow::Ok((load, draw, m.verts.len() / 3, m.parts))
            })();
            (p, r)
        })
        .collect();
    let wall = ms(t);
    let (mut l, mut d, mut fail) = (vec![], vec![], 0);
    let mut ok = vec![];
    for (p, r) in &res {
        match r {
            Ok(x) => {
                l.push(x.0);
                d.push(x.1);
                ok.push((x.2, p, x));
            }
            Err(e) => {
                fail += 1;
                println!("FAIL {}: {e:#}", p.display());
            }
        }
    }
    ok.sort_by_key(|x| std::cmp::Reverse(x.0));
    for (_, p, x) in ok.iter().take(8) {
        println!("{:<46} tris={:<9} parts={:<4} load {:.0}ms draw {:.1}ms", p.file_name().unwrap().to_string_lossy(), x.2, x.3, x.0, x.1);
    }
    println!("load {}\ndraw {}", stats(&mut l), stats(&mut d));
    println!("TOTAL files={} ok={} fail={fail} wall={wall:.0}ms peak_ws={:.0}MB", list.len(), ok.len(), peak_mb());
    Ok(())
}

/// 10,000 distinct 256px JPEG files made by repeating the real thumbnails.
fn cmd_thumbs(src: &Path, out: &Path) -> Result<()> {
    std::fs::create_dir_all(out)?;
    let jpgs: Vec<Vec<u8>> = files(src, |p| ext(p) == "png")
        .par_iter()
        .map(|p| {
            let mut b = vec![];
            let i = tex::decode(p)?.to_rgb8();
            image::codecs::jpeg::JpegEncoder::new_with_quality(&mut b, 85).encode_image(&i)?;
            anyhow::Ok(b)
        })
        .collect::<Result<_>>()?;
    (0..10_000).into_par_iter().try_for_each(|i| std::fs::write(out.join(format!("{i:05}.jpg")), &jpgs[i % jpgs.len()]))?;
    println!("10000 files from {} thumbnails, {} MB", jpgs.len(), (0..10_000).map(|i| jpgs[i % jpgs.len()].len()).sum::<usize>() >> 20);
    Ok(())
}

/// Contact sheet (8 columns) for checking results by eye; prints the file order.
fn cmd_sheet(src: &Path, out: &Path, filters: &[String]) -> Result<()> {
    let mut f = files(src, |p| ext(p) == "png");
    if !filters.is_empty() {
        f.retain(|p| filters.iter().any(|k| p.to_string_lossy().contains(k.as_str())));
    }
    let step = (f.len() as f64 / 48.0).max(1.0);
    let f: Vec<_> = (0..f.len().min(48)).map(|i| &f[(i as f64 * step) as usize]).collect();
    let mut s = image::RgbImage::from_pixel(8 * 164, f.len().div_ceil(8) as u32 * 164, image::Rgb([60, 20, 60]));
    for (i, p) in f.iter().enumerate() {
        let t = image::open(p)?.thumbnail(160, 160).to_rgb8();
        image::imageops::replace(&mut s, &t, (i % 8 * 164) as i64, (i / 8 * 164) as i64);
        println!("{},{} {}", i / 8, i % 8, p.file_stem().unwrap().to_string_lossy());
    }
    s.save(out)?;
    Ok(())
}
