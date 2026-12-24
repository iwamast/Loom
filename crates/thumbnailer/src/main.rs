#![cfg_attr(not(test), windows_subsystem = "windows")]
//! Thumbnail worker. Reads `Request` lines, writes `Reply` lines, exits when stdin closes.
mod mesh;
mod render;
mod tex;

use clio_thumbnailer::{Reply, Request, THUMB_SIZE};
use std::io::{BufRead, Write};
use std::path::Path;
use std::sync::{Arc, Condvar, Mutex, mpsc};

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

fn is_mesh(p: &Path) -> bool {
    p.extension().is_some_and(|e| e.eq_ignore_ascii_case("fbx") || e.eq_ignore_ascii_case("obj"))
}

fn estimate(p: &Path) -> u64 {
    let len = std::fs::metadata(p).map_or(0, |m| m.len());
    if is_mesh(p) { len * 8 } else { tex::decoded_size(p).unwrap_or(len * 8) }
}

fn save(out: &Path, rgb: &[u8], w: u32, h: u32) -> anyhow::Result<()> {
    std::fs::create_dir_all(out.parent().unwrap_or(Path::new(".")))?;
    let tmp = out.with_extension(format!("{}.tmp", std::process::id()));
    let mut buf = vec![];
    image::codecs::jpeg::JpegEncoder::new_with_quality(&mut buf, 88).encode(rgb, w, h, image::ExtendedColorType::Rgb8)?;
    std::fs::write(&tmp, buf)?;
    std::fs::rename(&tmp, out)?;
    Ok(())
}

fn process(r: &Request, gpu: &Mutex<Option<Arc<render::Gpu>>>) -> anyhow::Result<Reply> {
    let mut reply = Reply { id: r.id, ..Default::default() };
    if is_mesh(&r.path) {
        let m = mesh::load(&r.path)?;
        let gpu = {
            // Created on first use: most batches are textures only.
            let mut g = gpu.lock().unwrap();
            match &*g {
                Some(g) => g.clone(),
                None => g.insert(Arc::new(render::Gpu::new()?)).clone(),
            }
        };
        let rgb = gpu.render(&m, THUMB_SIZE)?;
        save(&r.out, &rgb, THUMB_SIZE, THUMB_SIZE)?;
        reply.triangles = Some(m.verts.len() as u64 / 3);
        reply.vertices = Some(m.vertices);
        reply.parts = Some(m.parts);
    } else {
        let t = tex::thumbnail(&r.path, THUMB_SIZE)?;
        save(&r.out, &t.rgb, t.w, t.h)?;
        (reply.width, reply.height) = (Some(t.src_w), Some(t.src_h));
        (reply.channels, reply.bits, reply.float) = (Some(t.channels), Some(t.bits), t.float);
    }
    Ok(reply)
}

/// Sharing violation (32), lock violation (33) or access denied (5) while another program writes.
fn is_busy(e: &anyhow::Error) -> bool {
    e.chain().any(|c| {
        let io = c.downcast_ref::<std::io::Error>();
        io.and_then(|e| e.raw_os_error()).is_some_and(|c| matches!(c, 5 | 32 | 33))
    }) || e.to_string().contains("os error 32")
}

fn main() {
    let threads = std::thread::available_parallelism().map_or(2, |n| n.get() / 3).clamp(1, 6);
    let (tx, rx) = mpsc::channel::<Request>();
    let rx = Arc::new(Mutex::new(rx));
    let gpu = Arc::new(Mutex::new(None));
    let budget = Arc::new(Budget::default());
    let workers: Vec<_> = (0..threads)
        .map(|_| {
            let (rx, gpu, budget) = (rx.clone(), gpu.clone(), budget.clone());
            std::thread::spawn(move || {
                loop {
                    let Ok(r) = rx.lock().unwrap().recv() else { return };
                    let _lease = budget.take(estimate(&r.path));
                    // A panic in a decoder fails that file only.
                    let res = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| process(&r, &gpu)));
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
    for line in std::io::stdin().lock().lines() {
        let Ok(line) = line else { break };
        if let Ok(r) = serde_json::from_str(&line) {
            let _ = tx.send(r);
        }
    }
    drop(tx);
    for w in workers {
        let _ = w.join();
    }
}
