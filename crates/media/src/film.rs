//! Pictures that move: GIF.
use anyhow::{Context, Result};
use image::{AnimationDecoder, Frames, RgbaImage};
use std::fs::File;
use std::io::BufReader;
use std::path::{Path, PathBuf};

/// All frames stay in memory if they take no more than this; else each round reads the file again.
const KEPT: usize = 256 << 20;

/// When each of its frames is seen.
#[derive(Clone, Debug, PartialEq)]
pub struct Film {
    path: PathBuf,
    /// In seconds. One more than there are frames: when it is over.
    from: Vec<f64>,
}

impl Film {
    /// None if it stands still. Only the head of each frame is read.
    pub fn open(path: &Path) -> Option<Self> {
        if !path.extension().is_some_and(|e| e.eq_ignore_ascii_case("gif")) {
            return None;
        }
        let mut o = gif::DecodeOptions::new();
        o.skip_frame_decoding(true);
        let mut d = o.read_info(BufReader::new(File::open(path).ok()?)).ok()?;
        let mut from = vec![0.0];
        // Of a damaged file as much as there is.
        while let Ok(Some(f)) = d.next_frame_info() {
            // Browsers take their time as well where a file says that there is none.
            let n = if f.delay < 2 { 10 } else { f.delay };
            from.push(from.last().unwrap() + n as f64 / 100.0);
        }
        (from.len() > 2).then(|| Self { path: path.into(), from })
    }

    pub fn frames(&self) -> usize {
        self.from.len() - 1
    }

    pub fn seconds(&self) -> f64 {
        *self.from.last().unwrap()
    }

    /// Where it is `seconds` after `at`: the whole part is a frame, the rest how much of its time is over. After the last
    /// one it begins again.
    pub fn after(&self, at: f64, seconds: f64) -> f64 {
        let n = (at.max(0.0) as usize).min(self.frames() - 1);
        let long = |n: usize| self.from[n + 1] - self.from[n];
        let t = (self.from[n] + (at - n as f64).clamp(0.0, 1.0) * long(n) + seconds).rem_euclid(self.seconds());
        let n = self.from[1..].partition_point(|f| *f <= t).min(self.frames() - 1);
        n as f64 + ((t - self.from[n]) / long(n)).clamp(0.0, 0.999)
    }
}

/// Each frame is laid on the ones before it, so that they can only be read in turn.
pub struct Reel {
    film: Film,
    frames: Option<Frames<'static>>,
    /// The number of the next one.
    next: usize,
    kept: Vec<RgbaImage>,
    keeps: bool,
    last: Option<RgbaImage>,
    /// Where nothing can be read any more.
    end: usize,
}

impl Reel {
    pub fn new(film: &Film) -> Self {
        Self { film: film.clone(), frames: None, next: 0, kept: vec![], keeps: false, last: None, end: usize::MAX }
    }

    /// Where the file is damaged, the last one that can be read.
    pub fn frame(&mut self, n: usize) -> Result<&RgbaImage> {
        let mut n = n.min(self.film.frames() - 1).min(self.end.saturating_sub(1));
        while self.kept.len() <= n {
            if !self.keeps && self.last.is_some() && self.next == n + 1 {
                return Ok(self.last.as_ref().unwrap());
            }
            if self.frames.is_none() || self.next > n {
                let d = image::codecs::gif::GifDecoder::new(BufReader::new(File::open(&self.film.path)?))?;
                let (w, h) = image::ImageDecoder::dimensions(&d);
                self.keeps = w as usize * h as usize * 4 * self.film.frames() <= KEPT;
                (self.frames, self.next, self.last) = (Some(d.into_frames()), 0, None);
                self.kept.clear();
            }
            match self.frames.as_mut().unwrap().next() {
                Some(Ok(f)) => {
                    self.next += 1;
                    if self.keeps { self.kept.push(f.into_buffer()) } else { self.last = Some(f.into_buffer()) }
                }
                _ if self.next == 0 => anyhow::bail!("no frames"),
                _ => {
                    self.end = self.next;
                    n = n.min(self.end - 1);
                }
            }
        }
        self.kept.get(n).context("no frame")
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn gif(frames: &[(u8, u16)]) -> (tempfile::TempDir, PathBuf) {
        let d = tempfile::tempdir().unwrap();
        let p = d.path().join("a.GIF");
        let mut e = gif::Encoder::new(File::create(&p).unwrap(), 2, 2, &[0, 0, 0, 250, 0, 0, 0, 250, 0]).unwrap();
        for (n, (ink, delay)) in frames.iter().enumerate() {
            // After the first one each changes a single pixel.
            let f = if n == 0 { gif::Frame { width: 2, height: 2, buffer: vec![*ink; 4].into(), ..Default::default() } } else { gif::Frame { width: 1, height: 1, buffer: vec![*ink].into(), ..Default::default() } };
            e.write_frame(&gif::Frame { delay: *delay, ..f }).unwrap();
        }
        drop(e);
        (d, p)
    }

    #[test]
    fn time() {
        let (_d, p) = gif(&[(1, 50), (2, 100), (1, 0)]);
        let f = Film::open(&p).unwrap();
        assert_eq!((f.frames(), (f.seconds() * 100.0).round()), (3, 160.0));
        let at = |from, s| (f.after(from, s) * 100.0).round() / 100.0;
        assert_eq!([at(0.0, 0.25), at(0.5, 0.25), at(0.0, 1.0), at(1.5, 0.55), at(2.0, 0.1), at(0.0, 16.25)], [0.5, 1.0, 1.5, 2.5, 0.0, 0.5]);
        let (_d, p) = gif(&[(1, 50)]);
        assert_eq!(Film::open(&p), None);
        assert_eq!(Film::open(Path::new("a.png")), None);
    }

    #[test]
    fn pictures() {
        let (_d, p) = gif(&[(1, 5), (2, 5), (0, 5)]);
        let mut r = Reel::new(&Film::open(&p).unwrap());
        for keeps in [true, false] {
            for n in [0, 1, 1, 2, 0, 2, 9] {
                let i = r.frame(n).unwrap();
                assert_eq!((i.get_pixel(0, 0).0, i.get_pixel(1, 1).0), ([[250, 0, 0, 255], [0, 250, 0, 255], [0, 0, 0, 255]][n.min(2)], [250, 0, 0, 255]), "{n}");
                if !keeps {
                    // As with one that is too large.
                    (r.keeps, r.last) = (false, r.kept.pop().or(r.last.take()));
                    r.kept.clear();
                }
            }
        }
        // Cut off in the last one.
        let all = std::fs::read(&p).unwrap();
        for n in 0..all.len() {
            std::fs::write(&p, &all[..n]).unwrap();
            if let Some(f) = Film::open(&p) {
                let mut r = Reel::new(&f);
                let _ = (r.frame(2).is_ok(), r.frame(0).is_ok(), r.frame(2).is_ok());
            }
        }
    }
}
