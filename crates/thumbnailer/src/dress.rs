//! Finds and reads what the materials of a model look like.
use clio_media::mesh::MeshData;
use clio_media::model::Named;
use clio_media::places::{self, Found};
use clio_media::tex;
use clio_thumbnailer::Dress;
use clio_thumbnailer::looks::{Coat, Looks};
use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex, OnceLock};
use std::time::SystemTime;

/// Enough for a picture that covers all of a small one.
const SIDE: u32 = 512;
/// Pictures that are kept, as models of one project share many.
const KEPT: usize = 48;

#[derive(Default)]
pub struct Known {
    root: PathBuf,
    /// By name, in small letters.
    images: Arc<HashMap<String, Vec<String>>>,
    looks: Arc<Looks>,
}

impl Known {
    pub fn with_images(&self, root: PathBuf, rels: Vec<String>) -> Self {
        let mut images = HashMap::<_, Vec<_>>::new();
        for r in rels {
            images.entry(r.rsplit('/').next().unwrap_or(&r).to_lowercase()).or_default().push(r);
        }
        Self { root, images: Arc::new(images), looks: self.looks.clone() }
    }

    pub fn with_looks(&self, looks: Looks) -> Self {
        Self { root: self.root.clone(), images: self.images.clone(), looks: Arc::new(looks) }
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
        let picture = |i: Option<u32>| d.textures.get(i? as usize).and_then(|t| coats.read(&self.find(path, &dir, t)?));
        let worn = d.materials.iter().map(|mat| {
            let ue = self.looks.of(&stem, &mat.name, d.materials.len() == 1).and_then(|c| match c {
                Coat::Color(c) => Some(Worn { color: Some(*c), ..Default::default() }),
                Coat::Picture(p, _) if places::online(p) == Some(false) => coats.read(p).map(|p| Worn { base: Some(p), ..Default::default() }),
                Coat::Picture(..) => None,
            });
            let base = ue.unwrap_or_else(|| Worn { base: picture(mat.base), ..Default::default() });
            // An alpha channel that is full everywhere cuts nothing.
            Worn { cut: picture(mat.cut).filter(|c| mat.cut != mat.base || c.holes), ..base }
        }).collect();
        let materials: Vec<String> = d.materials.iter().map(|m| m.name.clone()).collect();
        let mut pictures: Vec<String> = d.textures.iter().map(|t| places::last(t).to_lowercase()).collect();
        pictures.sort();
        pictures.dedup();
        (worn, Dress { sign: self.looks.sign(&stem, &materials), materials, pictures })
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

type Shelf = Vec<((PathBuf, Option<SystemTime>), Arc<OnceLock<Option<Arc<Picture>>>>)>;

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
        let key = (p.to_path_buf(), std::fs::metadata(p).and_then(|m| m.modified()).ok());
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
            let img = std::panic::catch_unwind(|| tex::rgba(p, SIDE)).ok()?.ok()?;
            Some(Arc::new(Picture::new(img)))
        }).clone()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use clio_media::mesh;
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
        assert_eq!((dress.materials.len(), dress.pictures), (5, vec!["b.png".to_string(), "bad.png".into(), "leaf.png".into()]));
    }
}
