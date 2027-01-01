//! Decoded thumbnails for the screen, bounded by size and freed from the GPU when evicted.
use gpui::{RenderImage, Window};
use smallvec::smallvec;
use std::collections::{HashMap, HashSet};
use std::path::PathBuf;
use std::sync::{Arc, Condvar, Mutex};

const LIMIT: usize = 56 << 20;
const THREADS: usize = 4;

/// Thumbnail key and whether the full 256 px version is needed (128 px otherwise).
pub type Id = (u64, bool);

pub struct Want {
    pub id: Id,
    pub path: PathBuf,
    pub rel: String,
}

pub struct Loaded {
    pub id: Id,
    pub rel: String,
    pub image: Option<Arc<RenderImage>>,
}

#[derive(Default)]
struct Queue {
    want: Mutex<Vec<Want>>,
    cv: Condvar,
}

struct Slot {
    image: Arc<RenderImage>,
    bytes: usize,
    used: u64,
    /// Shown only until the new one is read.
    old: bool,
}

pub struct Images {
    slots: HashMap<Id, Slot>,
    bytes: usize,
    loading: HashSet<Id>,
    queue: Arc<Queue>,
    tick: u64,
    /// Replaced, but still with the graphics card.
    gone: Vec<Arc<RenderImage>>,
}

/// What cannot be seen has a colour too, which must not get into the edges.
fn shrink(mut img: image::RgbaImage) -> image::RgbaImage {
    img.pixels_mut().for_each(|p| (0..3).for_each(|c| p.0[c] = (p.0[c] as u32 * p.0[3] as u32 / 255) as u8));
    let mut b = image::DynamicImage::from(img).thumbnail(128, 128).into_rgba8();
    b.pixels_mut().filter(|p| p.0[3] > 0).for_each(|p| (0..3).for_each(|c| p.0[c] = (p.0[c] as u32 * 255 / p.0[3] as u32).min(255) as u8));
    b
}

fn load(w: &Want) -> Option<(Arc<RenderImage>, usize)> {
    // The ones that are transparent in places are PNG, whatever their name says.
    let img = image::ImageReader::open(&w.path).ok()?.with_guessed_format().ok()?.decode().ok()?;
    let small = !w.id.1 && img.width().max(img.height()) > 128;
    let mut b = match small {
        true if img.color().has_alpha() => shrink(img.into_rgba8()),
        true => img.thumbnail(128, 128).into_rgba8(),
        false => img.into_rgba8(),
    };
    b.pixels_mut().for_each(|p| p.0.swap(0, 2)); // GPUI expects BGRA
    let n = b.len();
    Some((Arc::new(RenderImage::new(smallvec![image::Frame::new(b)])), n))
}

impl Images {
    pub fn new(done: impl Fn(Loaded) + Send + Clone + 'static) -> Self {
        let queue = Arc::new(Queue::default());
        for _ in 0..THREADS {
            let (q, done) = (queue.clone(), done.clone());
            std::thread::spawn(move || {
                loop {
                    let w = {
                        let mut v = q.want.lock().unwrap();
                        loop {
                            match v.pop() {
                                Some(w) => break w,
                                None => v = q.cv.wait(v).unwrap(),
                            }
                        }
                    };
                    let image = load(&w).map(|i| i.0);
                    done(Loaded { id: w.id, rel: w.rel, image });
                }
            });
        }
        Self { slots: HashMap::new(), bytes: 0, loading: HashSet::new(), queue, tick: 0, gone: vec![] }
    }

    pub fn get(&mut self, id: Id) -> Option<Arc<RenderImage>> {
        let tick = self.tick;
        // The other size is a fine stand-in while the right one loads.
        let id = if self.slots.contains_key(&id) { id } else { (id.0, !id.1) };
        self.slots.get_mut(&id).map(|s| {
            s.used = tick;
            s.image.clone()
        })
    }

    pub fn has(&self, id: Id) -> bool {
        self.slots.get(&id).is_some_and(|s| !s.old)
    }

    /// The picture of this file was made anew.
    pub fn outdate(&mut self, key: u64) {
        for big in [false, true] {
            if let Some(s) = self.slots.get_mut(&(key, big)) {
                s.old = true;
            }
        }
    }

    pub fn insert(&mut self, l: &Loaded) {
        self.loading.remove(&l.id);
        if let Some(image) = &l.image {
            let bytes = image.as_bytes(0).map_or(0, <[u8]>::len);
            let slot = Slot { image: image.clone(), bytes, used: self.tick, old: false };
            self.bytes += bytes;
            if let Some(old) = self.slots.insert(l.id, slot) {
                self.bytes -= old.bytes;
                self.gone.push(old.image);
            }
        }
    }

    /// Replaces the load queue (most wanted first) and drops images over the limit.
    pub fn frame(&mut self, want: Vec<Want>, window: &mut Window) {
        let mut q = self.queue.want.lock().unwrap();
        for w in q.drain(..) {
            self.loading.remove(&w.id);
        }
        for w in want.into_iter().rev() {
            if !self.has(w.id) && self.loading.insert(w.id) {
                q.push(w);
            }
        }
        drop(q);
        self.queue.cv.notify_all();
        for i in self.gone.drain(..) {
            let _ = window.drop_image(i);
        }
        if self.bytes > LIMIT {
            let mut old: Vec<_> = self.slots.iter().filter(|(_, s)| s.used < self.tick).map(|(i, s)| (s.used, *i)).collect();
            old.sort_unstable();
            for (_, id) in old {
                if self.bytes <= LIMIT * 9 / 10 {
                    break;
                }
                let s = self.slots.remove(&id).unwrap();
                self.bytes -= s.bytes;
                let _ = window.drop_image(s.image);
            }
        }
        self.tick += 1;
    }

    pub fn clear(&mut self, window: &mut Window) {
        self.queue.want.lock().unwrap().clear();
        self.loading.clear();
        self.bytes = 0;
        for (_, s) in self.slots.drain() {
            let _ = window.drop_image(s.image);
        }
    }
}
