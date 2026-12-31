//! Which files the pictures of a model are, and which pictures can be a light from all around. Nothing here reads more
//! than the first bytes of a file, and nothing at all of one that would have to be downloaded.
use clio_viewer::Texture;
use std::io::{BufRead, Read};
use std::path::{Component, Path, PathBuf, Prefix};

#[derive(Clone, Debug, PartialEq)]
pub enum Found {
    Here(PathBuf),
    /// Not in the project.
    Outside(PathBuf),
    /// Reading it would download it.
    Online(PathBuf),
    Missing,
}

/// The last part of a path that was written on any system.
pub fn last(t: &Texture) -> &str {
    let p = if t.rel.is_empty() { &t.abs } else { &t.rel };
    p.rsplit(['/', '\\']).next().unwrap_or("")
}

/// Whether it would have to be downloaded, or nothing if there is no such file.
fn online(p: &Path) -> Option<bool> {
    use std::os::windows::fs::MetadataExt;
    let m = std::fs::metadata(p).ok().filter(|m| m.is_file())?;
    Some(m.file_attributes() & clio_catalog::ONLINE != 0)
}

fn server(p: &Path) -> Option<String> {
    match p.components().next() {
        Some(Component::Prefix(x)) => match x.kind() {
            Prefix::UNC(s, _) | Prefix::VerbatimUNC(s, _) => Some(s.to_string_lossy().to_lowercase()),
            _ => None,
        },
        _ => None,
    }
}

/// A path from another computer may name anything. Only drives, and the server where the project is, are asked.
fn far(t: &Texture, root: &Path) -> Option<PathBuf> {
    let p = PathBuf::from(t.abs.replace('/', "\\"));
    let Some(Component::Prefix(x)) = p.components().next() else { return None };
    match x.kind() {
        Prefix::Disk(_) => p.is_absolute().then_some(p),
        Prefix::UNC(..) => (server(&p) == server(root)).then_some(p),
        _ => None,
    }
}

/// Without asking the disk what `..` leads to.
fn tidy(p: &Path) -> PathBuf {
    let mut out = PathBuf::new();
    for c in p.components() {
        match c {
            Component::ParentDir => drop(out.pop()),
            Component::CurDir => {}
            c => out.push(c),
        }
    }
    out
}

/// How many folders one goes up and down from a folder to a file.
fn steps(dir: &str, file: &str) -> usize {
    let split = |s: &str| s.split('/').filter(|x| !x.is_empty()).map(str::to_lowercase).collect::<Vec<_>>();
    let (a, mut b) = (split(dir), split(file));
    b.pop();
    let same = a.iter().zip(&b).take_while(|(x, y)| x == y).count();
    a.len() + b.len() - 2 * same
}

pub fn inside(p: &Path, root: &Path) -> Option<String> {
    let rest = |a: &str, b: &str| a.get(..b.len()).is_some_and(|x| x.eq_ignore_ascii_case(b)).then(|| a[b.len()..].to_string());
    let (p, root) = (p.to_string_lossy().replace('/', "\\"), root.to_string_lossy().replace('/', "\\"));
    let r = rest(&p, root.trim_end_matches('\\'))?;
    r.strip_prefix('\\').map(|r| r.replace('\\', "/"))
}

/// First where the model says from its own folder, then a file of the same name in the project, the nearest one,
/// and last where it was on the computer that wrote the model.
/// `same`: files of the project with that name. `dir`: the folder of the model in the project.
pub fn find(root: &Path, model: &Path, dir: &str, t: &Texture, same: &[String]) -> Found {
    let rel = Path::new(&t.rel);
    let rel = (!t.rel.is_empty() && !rel.has_root() && !matches!(rel.components().next(), Some(Component::Prefix(_)))).then(|| tidy(&model.with_file_name("").join(rel)));
    let mut near: Vec<&String> = same.iter().collect();
    near.sort_by_key(|r| (steps(dir, r), r.to_lowercase(), *r));
    let here = near.into_iter().map(|r| root.join(r.replace('/', "\\")));
    for p in rel.into_iter().chain(here).chain(far(t, root)) {
        let out = inside(&p, root).is_none();
        // Such a drive says nothing about where its files are.
        match online(&p) {
            None => {}
            Some(true) => return Found::Online(p),
            Some(false) if out && crate::outside::mute(&p) => return Found::Online(p),
            Some(false) => return if out { Found::Outside(p) } else { Found::Here(p) },
        }
    }
    Found::Missing
}

/// Width and height, from the head of the file. By what is in it, as when it is read later: the name may be wrong.
fn size_of(p: &Path) -> Option<(u32, u32)> {
    let mut r = std::io::BufReader::new(std::fs::File::open(p).ok()?.take(1 << 20));
    let mut magic = [0; 8];
    r.read_exact(&mut magic).ok()?;
    let four = |r: &mut dyn Read| {
        let mut b = [0; 4];
        r.read_exact(&mut b).ok().map(|_| b)
    };
    if magic == *b"\x89PNG\r\n\x1a\n" {
        four(&mut r)?;
        four(&mut r)?;
        return Some((u32::from_be_bytes(four(&mut r)?), u32::from_be_bytes(four(&mut r)?)));
    }
    if magic.starts_with(b"#?") {
        let mut line = vec![];
        for _ in 0..200 {
            line.clear();
            r.read_until(b'\n', &mut line).ok()?;
            let w: Vec<&str> = std::str::from_utf8(&line).unwrap_or("").split_whitespace().collect();
            if let [a, h, b, w] = w[..] {
                if a.ends_with('Y') && b.ends_with('X') && a.len() == 2 {
                    return Some((w.parse().ok()?, h.parse().ok()?));
                }
            }
        }
    }
    if magic.starts_with(&[0x76, 0x2f, 0x31, 0x01]) {
        for _ in 0..200 {
            let (mut name, mut kind) = (vec![], vec![]);
            r.read_until(0, &mut name).ok()?;
            if name.len() <= 1 {
                break;
            }
            r.read_until(0, &mut kind).ok()?;
            let n = u32::from_le_bytes(four(&mut r)?);
            if name == b"dataWindow\0" && n == 16 {
                let v = [four(&mut r)?, four(&mut r)?, four(&mut r)?, four(&mut r)?].map(|b| i32::from_le_bytes(b) as i64);
                return Some((u32::try_from(v[2] - v[0] + 1).ok()?, u32::try_from(v[3] - v[1] + 1).ok()?));
            }
            std::io::copy(&mut r.by_ref().take(n as u64), &mut std::io::sink()).ok()?;
        }
    }
    None
}

/// Files that may be a light from all around, by their names.
pub fn may_light(rel: &str) -> bool {
    rel.rsplit_once('.').is_some_and(|(_, e)| ["hdr", "exr"].iter().any(|x| e.eq_ignore_ascii_case(x)))
}

/// Why this cannot be the light, if so.
pub fn lights(p: &Path, root: &Path) -> Result<(), String> {
    use crate::ui::words;
    match online(p) {
        None => return Err(words::IMAGE_MISSING.into()),
        Some(o) if o || inside(p, root).is_none() && crate::outside::mute(p) => return Err(words::IMAGE_ONLINE.into()),
        _ => {}
    }
    match size_of(p) {
        Some((w, h)) if h > 0 && w.abs_diff(h.saturating_mul(2)) <= 2 + h / 100 => Ok(()),
        Some((w, h)) => Err(crate::listing::fill(words::IMAGE_SHAPE, &[&w, &h])),
        None => Err(words::IMAGE_UNREADABLE.into()),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::fs;

    #[test]
    fn pictures_of_a_model() {
        let d = tempfile::tempdir().unwrap();
        let root = d.path().join("proj");
        for f in ["proj/Mesh/A/m.fbx", "proj/Tex/a.png", "proj/Mesh/Tex/b.png", "proj/Mesh/A/sub/b.png", "proj/Tex/b.png", "out/c.png", "out/a.png"] {
            let p = d.path().join(f);
            fs::create_dir_all(p.parent().unwrap()).unwrap();
            fs::write(p, "x").unwrap();
        }
        let model = root.join("Mesh/A/m.fbx");
        let find = |rel: &str, abs: &str, same: &[&str]| find(&root, &model, "Mesh/A", &Texture { rel: rel.into(), abs: abs.into() }, &same.iter().map(|s| s.to_string()).collect::<Vec<_>>());
        let at = |r: &str| d.path().join(r.replace('/', "\\"));
        let out = d.path().join("out/a.png").to_string_lossy().replace('\\', "/");
        // Where the model says, before the same name; the same name, before where it once was.
        assert_eq!(find("..\\..\\Tex\\a.png", &out, &["Mesh/Tex/b.png"]), Found::Here(at("proj/Tex/a.png")));
        assert_eq!(find("..\\Tex\\a.png", &out, &["Tex/a.png"]), Found::Here(at("proj/Tex/a.png")));
        assert_eq!(find("..\\Tex\\a.png", &out, &[]), Found::Outside(at("out/a.png")));
        assert_eq!(find("..\\..\\..\\out\\c.png", "", &[]), Found::Outside(at("out/c.png")));
        // The nearest folder, whatever the order they come in.
        for same in [["Tex/b.png", "Mesh/Tex/b.png", "Mesh/A/sub/b.png"], ["Mesh/A/sub/b.png", "Mesh/Tex/b.png", "Tex/b.png"]] {
            assert_eq!(find("b.png", "", &same), Found::Here(at("proj/Mesh/A/sub/b.png")));
        }
        assert_eq!([steps("Mesh/A", "Mesh/A/b"), steps("Mesh/A", "Mesh/B/b"), steps("", "x/y/b"), steps("Mesh/A", "b")], [0, 2, 2, 2]);
        // Paths that lead nowhere, or to another computer.
        for abs in ["", "/Users/x/a.png", "\\\\nowhere\\x\\a.png", "\\\\.\\PhysicalDrive0", "\\\\?\\C:\\x", "Q:/no/a.png", "a.png"] {
            assert_eq!(find("C:\\no\\a.png", abs, &[]), Found::Missing, "{abs}");
        }
        assert_eq!(inside(&at("PROJ/Tex/a.png"), &root), Some("Tex/a.png".into()));
        assert_eq!(inside(&at("proj2/a.png"), &root), None);
        assert_eq!(last(&Texture { rel: "..\\x/y.png".into(), abs: "z".into() }), "y.png");
    }

    #[test]
    fn heads_of_panoramas() {
        let d = tempfile::tempdir().unwrap();
        let w = |n: &str, b: &[u8]| {
            fs::write(d.path().join(n), b).unwrap();
            lights(&d.path().join(n), d.path())
        };
        assert_eq!(w("a.hdr", b"#?RADIANCE\n# made by x\nFORMAT=32-bit_rle_rgbe\n\n-Y 1024 +X 2048\n..."), Ok(()));
        assert!(w("b.hdr", b"#?RGBE\nFORMAT=32-bit_rle_rgbe\n\n-Y 512 +X 512\n").unwrap_err().contains("512 × 512"));
        let exr = |x: i32, y: i32| {
            let mut b = vec![0x76, 0x2f, 0x31, 0x01, 2, 0, 0, 0];
            b.extend(b"compression\0compression\0\x01\0\0\0\x03dataWindow\0box2i\0\x10\0\0\0");
            [-5, 10, x - 6, y + 9].iter().for_each(|v: &i32| b.extend(v.to_le_bytes()));
            b.push(0);
            b
        };
        assert_eq!((w("a.exr", &exr(400, 200)), w("b.exr", &exr(400, 300)).is_err()), (Ok(()), true));
        // A picture of another kind under this name is read by what is in it.
        assert_eq!(w("c.hdr", b"\x89PNG\r\n\x1a\n\0\0\0\x0dIHDR\0\0\x08\0\0\0\x04\0"), Ok(()));
        for b in [&b""[..], b"nothing", b"#?RADIANCE\n\n", &exr(400, 200)[..40]] {
            assert!(w("d.hdr", b).unwrap_err().contains("読めません"));
        }
        assert!(lights(&d.path().join("none.hdr"), d.path()).unwrap_err().contains("見つかりません"));
        assert!(may_light("a/B.HDR") && may_light("x.exr") && !may_light("hdr") && !may_light("a.hdr.png"));
    }
}
