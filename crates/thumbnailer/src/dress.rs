//! Finds and reads what the materials of a model look like.
use loom_media::mesh::MeshData;
use loom_media::model::Named;
use loom_media::places::{self, Found};
use loom_media::tex;
use loom_thumbnailer::Dress;
use loom_thumbnailer::looks::{Coat, Cut, Cuts, Looks};
use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex, OnceLock};
use std::time::SystemTime;

/// Enough for a picture that covers all of a small one.
const SIDE: u32 = 512;
/// Pictures that are kept, as models of one project share many.
const KEPT: usize = 48;

#[derive(Clone, Default)]
pub struct Known {
    root: PathBuf,
    /// By name, in small letters.
    images: Arc<HashMap<String, Vec<String>>>,
    looks: Arc<Looks>,
    cuts: Arc<Cuts>,
}

impl Known {
    pub fn with_images(&self, root: PathBuf, rels: Vec<String>) -> Self {
        let mut images = HashMap::<_, Vec<_>>::new();
        for r in rels {
            images.entry(r.rsplit('/').next().unwrap_or(&r).to_lowercase()).or_default().push(r);
        }
        Self { root, images: Arc::new(images), ..self.clone() }
    }

    pub fn with_looks(&self, looks: Looks) -> Self {
        Self { looks: Arc::new(looks), ..self.clone() }
    }

    pub fn with_cuts(&self, cuts: Cuts) -> Self {
        Self { cuts: Arc::new(cuts), ..self.clone() }
    }

    fn find(&self, model: &Path, dir: &str, t: &Named) -> Option<PathBuf> {
        let same = self.images.get(&places::last(t).to_lowercase()).map_or(&[][..], |v| v);
        match places::find(&self.root, model, dir, t, same) {
            Found::Here(p) | Found::Outside(p) => Some(p),
            Found::Online(_) | Found::Missing => None,
        }
    }

    /// What to draw each of the groups of the model with, and what that depends on. Unreal comes first, then what the
    /// file says; what cannot be read is as if it were not there.
    pub fn dress(&self, path: &Path, m: &MeshData, coats: &Wardrobe) -> (Vec<Worn>, Dress) {
        let stem = path.file_stem().unwrap_or_default().to_string_lossy().into_owned();
        let dir = places::inside(path, &self.root).and_then(|r| r.rsplit_once('/').map(|p| p.0.to_string())).unwrap_or_default();
        let d = &m.dress;
        let file = |i: Option<u32>| d.textures.get(i? as usize).and_then(|t| self.find(path, &dir, t));
        let (mut bases, mut cutters) = (vec![], vec![]);
        let worn = d.materials.iter().map(|mat| {
            let ue = self.looks.of(&stem, &mat.name, d.materials.len() == 1).and_then(|c| match c {
                Coat::Color(c) => Some((Worn { color: Some(*c), ..Default::default() }, None)),
                Coat::Picture(p, _) if places::online(p) == Some(false) => coats.read(p).map(|i| (Worn { base: Some(i), ..Default::default() }, Some(p.clone()))),
                Coat::Picture(..) => None,
            });
            let (base, from) = ue.unwrap_or_else(|| {
                let p = file(mat.base);
                (Worn { base: p.as_ref().and_then(|p| coats.read(p)), ..Default::default() }, p)
            });
            // What the project has for that picture knows better than the file, as in the viewer.
            if let Some(rel) = from.and_then(|p| places::inside(&p, &self.root)) {
                let by = self.cuts.of(&rel).and_then(|c| {
                    cutters.push(c.rel.rsplit('/').next().unwrap_or(&c.rel).to_lowercase());
                    coats.cutter(&self.root.join(&c.rel), c)
                });
                bases.push(rel);
                if let Some(c) = by {
                    return Worn { cut: Some(c).filter(|c| c.holes), ..base };
                }
            }
            // An alpha channel that is full everywhere cuts nothing.
            Worn { cut: file(mat.cut).and_then(|p| coats.read(&p)).filter(|c| mat.cut != mat.base || c.holes), ..base }
        }).collect();
        let materials: Vec<String> = d.materials.iter().map(|m| m.name.clone()).collect();
        let mut pictures: Vec<String> = d.textures.iter().map(|t| places::last(t).to_lowercase()).chain(cutters).collect();
        pictures.sort();
        pictures.dedup();
        bases.sort();
        bases.dedup();
        (worn, Dress { sign: self.looks.sign(&stem, &materials), cuts: self.cuts.sign(&bases), materials, pictures, bases })
    }
}

/// What a group is drawn with. The plain grey if there is neither a colour nor a picture.
#[derive(Clone, Default)]
pub struct Worn {
    pub color: Option<[u8; 3]>,
    pub base: Option<Arc<Picture>>,
    pub cut: Option<Arc<Picture>>,
}

/// With all its smaller versions, the largest first.
pub struct Picture {
    pub levels: Vec<image::RgbaImage>,
    /// Some of it is transparent.
    pub holes: bool,
}

impl Picture {
    fn new(mut img: image::RgbaImage) -> Self {
        let holes = img.pixels().any(|p| p.0[3] < 250);
        let mut levels = vec![];
        while img.width() > 1 || img.height() > 1 {
            let (w, h) = ((img.width() / 2).max(1), (img.height() / 2).max(1));
            let next = image::RgbaImage::from_fn(w, h, |x, y| {
                let at = |i: u32, n: u32| i.min(n - 1);
                let four = [(0, 0), (1, 0), (0, 1), (1, 1)].map(|(a, b)| img.get_pixel(at(x * 2 + a, img.width()), at(y * 2 + b, img.height())).0);
                image::Rgba(std::array::from_fn(|c| (four.iter().map(|p| p[c] as u32).sum::<u32>() / 4) as u8))
            });
            levels.push(std::mem::replace(&mut img, next));
        }
        levels.push(img);
        Self { levels, holes }
    }
}

/// A file as it is now, and the channel that is wanted as alpha, if only one is.
type Key = (PathBuf, Option<SystemTime>, Option<(u8, bool)>);
type Shelf = Vec<(Key, Arc<OnceLock<Option<Arc<Picture>>>>)>;

#[derive(Default)]
pub struct Wardrobe {
    /// The last one used is at the end.
    all: Mutex<Shelf>,
    /// Large files are read one at a time, so that several models do not fill the memory with them.
    reading: Mutex<()>,
}

impl Wardrobe {
    /// Two models that want the same picture at once read it once.
    fn read(&self, p: &Path) -> Option<Arc<Picture>> {
        self.take(p, None)
    }

    /// A channel in place of alpha, where it is not bent as a colour is.
    fn cutter(&self, p: &Path, c: &Cut) -> Option<Arc<Picture>> {
        self.take(p, Some((c.channel.min(3), c.inverted)))
    }

    fn take(&self, p: &Path, channel: Option<(u8, bool)>) -> Option<Arc<Picture>> {
        let key = (p.to_path_buf(), std::fs::metadata(p).and_then(|m| m.modified()).ok(), channel);
        let cell = {
            let mut all = self.all.lock().unwrap_or_else(|e| e.into_inner());
            let c = match all.iter().position(|x| x.0 == key) {
                Some(i) => all.remove(i),
                None => (key, Arc::default()),
            };
            let cell = c.1.clone();
            all.push(c);
            if all.len() > KEPT {
                all.remove(0);
            }
            cell
        };
        cell.get_or_init(|| {
            let small = tex::decoded_size(p).is_some_and(|n| n < 160 << 20);
            let _one = (!small).then(|| self.reading.lock().unwrap_or_else(|e| e.into_inner()));
            // A panic in a decoder costs the model its picture only.
            let mut img = std::panic::catch_unwind(|| tex::rgba(p, SIDE)).ok()?.ok()?;
            if let Some((c, inverted)) = channel {
                img.pixels_mut().for_each(|x| x.0[3] = if inverted { 255 - x.0[c as usize] } else { x.0[c as usize] });
            }
            Some(Arc::new(Picture::new(img)))
        }).clone()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use loom_media::mesh;
    use std::fs;

    #[test]
    fn unreal_then_the_file_then_nothing() {
        let d = tempfile::tempdir().unwrap();
        let root = d.path();
        fs::create_dir_all(root.join("M")).unwrap();
        fs::create_dir_all(root.join("T")).unwrap();
        let png = |n: &str, c: [u8; 4]| image::RgbaImage::from_pixel(8, 4, image::Rgba(c)).save(root.join(n)).unwrap();
        png("T/b.png", [0, 200, 0, 255]);
        png("M/leaf.png", [9, 9, 9, 40]);
        fs::write(root.join("M/bad.png"), "no picture").unwrap();
        fs::write(root.join("M/SM_X.mtl"), "newmtl a\nmap_Kd b.png\nnewmtl b\nmap_Kd b.png\nnewmtl c\nmap_Kd leaf.png\nmap_d leaf.png\nnewmtl e\nmap_Kd bad.png\n").unwrap();
        let faces: String = ["a", "b", "c", "e", "f"].iter().map(|m| format!("usemtl {m}\nf 1 2 3\n")).collect();
        let obj = root.join("M/SM_X.obj");
        fs::write(&obj, format!("mtllib SM_X.mtl\nv 0 0 0\nv 1 0 0\nv 1 1 0\n{faces}")).unwrap();
        let mut l = Looks::default();
        l.material("A", Coat::Color([1, 2, 3]));
        l.material("b", Coat::Picture(root.join("gone.png"), 0));
        let k = Known::default().with_images(root.into(), vec!["T/b.png".into()]).with_looks(l);
        let m = mesh::dressed(&obj).unwrap();
        let (w, dress) = k.dress(&obj, &m, &Wardrobe::default());
        assert_eq!((w[0].color, w[0].base.is_none()), (Some([1, 2, 3]), true));
        // What Unreal has is not on this computer, so the picture of the file it is.
        assert_eq!(w[1].base.as_ref().map(|p| p.levels[0].get_pixel(0, 0).0), Some([0, 200, 0, 255]));
        assert_eq!(w[1].base.as_ref().unwrap().levels.iter().map(|l| l.dimensions()).collect::<Vec<_>>(), [(8, 4), (4, 2), (2, 1), (1, 1)]);
        assert!(w[1].cut.is_none() && w[2].cut.is_some() && w[3].base.is_none() && w[4].base.is_none());
        assert_eq!(dress.bases, ["M/bad.png", "M/leaf.png", "T/b.png"]);
        assert_eq!((dress.materials.len(), dress.pictures), (5, vec!["b.png".to_string(), "bad.png".into(), "leaf.png".into()]));
    }

    #[test]
    fn a_picture_of_the_same_texture_cuts() {
        let d = tempfile::tempdir().unwrap();
        let root = d.path();
        let save = |n: &str, c: fn(u32) -> [u8; 4]| image::RgbaImage::from_fn(8, 8, |x, _| image::Rgba(c(x))).save(root.join(n)).unwrap();
        save("F.png", |_| [200, 0, 0, 255]);
        // Left is seen in its red, right in what is left of its green.
        save("F_Opacity.png", |x| if x < 4 { [255, 255, 0, 255] } else { [0, 0, 0, 255] });
        fs::write(root.join("f.mtl"), "newmtl a\nmap_Kd F.png\n").unwrap();
        let obj = root.join("f.obj");
        fs::write(&obj, "mtllib f.mtl\nusemtl a\nv 0 0 0\nv 1 0 0\nv 1 1 0\nf 1 2 3\n").unwrap();
        let m = mesh::dressed(&obj).unwrap();
        let bare = Known::default().with_images(root.into(), vec!["F.png".into(), "F_Opacity.png".into()]);
        let coats = Wardrobe::default();
        let cut = |channel, inverted| {
            let c = Cut { rel: "F_Opacity.png".into(), channel, inverted };
            let (w, d) = bare.with_cuts(Cuts::new([("f.PNG".to_string(), c)].into_iter())).dress(&obj, &m, &coats);
            (w[0].cut.as_ref().map(|p| [0, 7].map(|x| p.levels[0].get_pixel(x, 0).0[3])), d)
        };
        let (none, d0) = bare.dress(&obj, &m, &coats);
        assert!(none[0].cut.is_none() && none[0].base.is_some());
        let (a, d1) = cut(0, false);
        assert_eq!((a, cut(1, true).0), (Some([255, 0]), Some([0, 255])));
        // Nothing to cut in it.
        assert_eq!(cut(3, false).0, None);
        assert_eq!((d0.bases, d1.bases.clone()), (vec!["F.png".to_string()], vec!["F.png".to_string()]));
        assert!(d0.cuts != d1.cuts && d0.cuts == Cuts::default().sign(&d1.bases) && d1.pictures == ["f.png", "f_opacity.png"]);
    }
}
