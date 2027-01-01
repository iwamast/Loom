#![cfg_attr(not(test), windows_subsystem = "windows")]
//! Thumbnail worker. Reads `Request` lines, writes `Reply` lines, exits when stdin closes.
mod dress;
mod render;

use loom_media::{geo, is_busy, is_mesh, mesh, tex};
use loom_thumbnailer::{Reply, Request, THUMB_SIZE, Tell};
use dress::{Known, Wardrobe};
use image::ImageEncoder;
use std::io::{BufRead, Write};
use std::path::Path;
use std::sync::{Arc, Condvar, Mutex, mpsc};

/// It would take several times as much memory.
const LARGEST_GEO: u64 = 1 << 30;
/// Estimated bytes that may be decoded at once. A single larger file runs on its own.
const BUDGET: u64 = 1536 << 20;

#[derive(Default)]
struct Budget {
    used: Mutex<u64>,
    cv: Condvar,
}

impl Budget {
    fn take(self: &Arc<Self>, want: u64) -> Lease {
        let n = want.min(BUDGET);
        let mut u = self.used.lock().unwrap();
        while *u + n > BUDGET {
            u = self.cv.wait(u).unwrap();
        }
        *u += n;
        Lease(self.clone(), n)
    }
}

struct Lease(Arc<Budget>, u64);
impl Drop for Lease {
    fn drop(&mut self) {
        *self.0.used.lock().unwrap() -= self.1;
        self.0.cv.notify_all();
    }
}

fn estimate(p: &Path) -> u64 {
    let len = std::fs::metadata(p).map_or(0, |m| m.len());
    if geo::is_geo(p) {
        // Packed, and the ground has far more triangles than numbers.
        return len * 60;
    }
    if is_mesh(p) { len * 8 } else { tex::decoded_size(p).unwrap_or(len * 8) }
}

/// A PNG if there is an `alpha`, and a JPEG otherwise, under the same name: who reads it has to look at what it is.
fn save(out: &Path, rgb: &[u8], alpha: &[u8], w: u32, h: u32) -> anyhow::Result<()> {
    std::fs::create_dir_all(out.parent().unwrap_or(Path::new(".")))?;
    let tmp = out.with_extension(format!("{}.tmp", std::process::id()));
    let mut buf = vec![];
    if alpha.is_empty() {
        image::codecs::jpeg::JpegEncoder::new_with_quality(&mut buf, 88).encode(rgb, w, h, image::ExtendedColorType::Rgb8)?;
    } else {
        let all: Vec<u8> = rgb.chunks_exact(3).zip(alpha).flat_map(|(c, a)| [c[0], c[1], c[2], *a]).collect();
        image::codecs::png::PngEncoder::new(&mut buf).write_image(&all, w, h, image::ExtendedColorType::Rgba8)?;
    }
    std::fs::write(&tmp, buf)?;
    std::fs::rename(&tmp, out)?;
    Ok(())
}

fn process(r: &Request, known: &Known, coats: &Wardrobe, gpu: &Mutex<Option<Arc<render::Gpu>>>) -> anyhow::Result<Reply> {
    let mut reply = Reply { id: r.id, ..Default::default() };
    if geo::is_geo(&r.path) && std::fs::metadata(&r.path)?.len() > LARGEST_GEO {
        anyhow::bail!("1 GB を超えるため、サムネイルを作りません");
    }
    if is_mesh(&r.path) {
        let m = if r.dress { mesh::dressed(&r.path)? } else { mesh::load(&r.path, false)? };
        let worn = if r.dress {
            let (worn, dress) = known.dress(&r.path, &m, coats);
            reply.dress = Some(dress);
            worn
        } else {
            vec![]
        };
        let gpu = {
            // Created on first use: most batches are textures only.
            let mut g = gpu.lock().unwrap();
            match &*g {
                Some(g) => g.clone(),
                None => g.insert(Arc::new(render::Gpu::new()?)).clone(),
            }
        };
        let rgb = gpu.render(&m, &worn, THUMB_SIZE)?;
        save(&r.out, &rgb, &[], THUMB_SIZE, THUMB_SIZE)?;
        // Curves alone are not a model with few of them.
        reply.triangles = Some(m.verts.len() as u64 / 3).filter(|n| *n > 0);
        reply.vertices = Some(m.vertices);
        reply.parts = Some(m.parts);
    } else {
        let t = tex::thumbnail(&r.path, THUMB_SIZE, r.cut)?;
        save(&r.out, &t.rgb, &t.alpha, t.w, t.h)?;
        if t.src_w > 0 {
            (reply.width, reply.height) = (Some(t.src_w), Some(t.src_h));
            (reply.channels, reply.bits, reply.float) = (Some(t.channels), Some(t.bits), t.float);
        }
    }
    Ok(reply)
}

fn main() {
    if loom_media::pdf::serve() {
        return;
    }
    let threads = std::thread::available_parallelism().map_or(2, |n| n.get() / 3).clamp(1, 6);
    let (tx, rx) = mpsc::channel::<(Request, Arc<Known>)>();
    let rx = Arc::new(Mutex::new(rx));
    let gpu = Arc::new(Mutex::new(None));
    let budget = Arc::new(Budget::default());
    let coats = Arc::new(Wardrobe::default());
    let workers: Vec<_> = (0..threads)
        .map(|_| {
            let (rx, gpu, budget, coats) = (rx.clone(), gpu.clone(), budget.clone(), coats.clone());
            std::thread::spawn(move || {
                loop {
                    let Ok((r, known)) = rx.lock().unwrap().recv() else { return };
                    let _lease = budget.take(estimate(&r.path));
                    // A panic in a decoder fails that file only.
                    let res = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| process(&r, &known, &coats, &gpu)));
                    let reply = match res {
                        Ok(Ok(rep)) => rep,
                        Ok(Err(e)) => {
                            Reply { id: r.id, busy: is_busy(&e), error: Some(format!("{e:#}")), ..Default::default() }
                        }
                        Err(_) => Reply { id: r.id, error: Some("decoder panicked".into()), ..Default::default() },
                    };
                    let mut line = serde_json::to_vec(&reply).unwrap();
                    line.push(b'\n');
                    let mut out = std::io::stdout().lock();
                    if out.write_all(&line).and_then(|_| out.flush()).is_err() {
                        std::process::exit(0); // the main window is gone
                    }
                }
            })
        })
        .collect();
    let mut known = Arc::new(Known::default());
    for line in std::io::stdin().lock().lines() {
        let Ok(line) = line else { break };
        match serde_json::from_str(&line) {
            Ok(Tell::Make(r)) => drop(tx.send((r, known.clone()))),
            Ok(Tell::Images(root, rels)) => known = Arc::new(known.with_images(root, rels)),
            Ok(Tell::Cuts(c)) => known = Arc::new(known.with_cuts(c)),
            Ok(Tell::Looks(l)) => known = Arc::new(known.with_looks(l)),
            Err(_) => {}
        }
    }
    drop(tx);
    for w in workers {
        let _ = w.join();
    }
}
