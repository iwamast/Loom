//! Which files the pictures of a model are. Nothing here reads more than what a folder says of a file, and nothing that
//! would have to be downloaded.
use crate::model::Named;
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
pub fn last(t: &Named) -> &str {
    let p = if t.rel.is_empty() { &t.abs } else { &t.rel };
    p.rsplit(['/', '\\']).next().unwrap_or("")
}

/// Files that are not on this computer, only in the cloud.
#[cfg(windows)]
fn far_away(m: &std::fs::Metadata) -> bool {
    std::os::windows::fs::MetadataExt::file_attributes(m) & (0x1000 | 0x4_0000 | 0x40_0000) != 0
}
#[cfg(not(windows))]
fn far_away(_: &std::fs::Metadata) -> bool {
    false
}

/// Whether it would have to be downloaded, or nothing if there is no such file.
pub fn online(p: &Path) -> Option<bool> {
    std::fs::metadata(p).ok().filter(|m| m.is_file()).map(|m| far_away(&m))
}

/// Google Drive shows a drive of its own, whose files do not tell whether they are here or only online.
#[cfg(windows)]
pub fn mute(p: &Path) -> bool {
    use windows::Win32::Storage::FileSystem::GetVolumeInformationW;
    use windows::core::HSTRING;
    let Some(root) = p.ancestors().last() else { return false };
    let mut name = [0u16; 261];
    let ok = unsafe { GetVolumeInformationW(&HSTRING::from(root.as_os_str()), Some(&mut name), None, None, None, None) }.is_ok();
    let name = String::from_utf16_lossy(&name).to_lowercase();
    ok && name.contains("google") && (name.contains("drive") || name.contains("ドライブ"))
}
#[cfg(not(windows))]
pub fn mute(_: &Path) -> bool {
    false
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
fn far(t: &Named, root: &Path) -> Option<PathBuf> {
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
pub fn find(root: &Path, model: &Path, dir: &str, t: &Named, same: &[String]) -> Found {
    let rel = Path::new(&t.rel);
    let rel = (!t.rel.is_empty() && !rel.has_root() && !matches!(rel.components().next(), Some(Component::Prefix(_)))).then(|| tidy(&model.with_file_name("").join(rel)));
    let mut near: Vec<&String> = same.iter().collect();
    near.sort_by_key(|r| (steps(dir, r), r.to_lowercase(), *r));
    let here = near.into_iter().map(|r| root.join(r.replace('/', std::path::MAIN_SEPARATOR_STR)));
    for p in rel.into_iter().chain(here).chain(far(t, root)) {
        let out = inside(&p, root).is_none();
        // Such a drive says nothing about where its files are.
        match online(&p) {
            None => {}
            Some(true) => return Found::Online(p),
            Some(false) if out && mute(&p) => return Found::Online(p),
            Some(false) => return if out { Found::Outside(p) } else { Found::Here(p) },
        }
    }
    Found::Missing
}

// Drives and their letters, as the models name them.
#[cfg(all(test, windows))]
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
        let find = |rel: &str, abs: &str, same: &[&str]| find(&root, &model, "Mesh/A", &Named { rel: rel.into(), abs: abs.into() }, &same.iter().map(|s| s.to_string()).collect::<Vec<_>>());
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
        assert_eq!(last(&Named { rel: "..\\x/y.png".into(), abs: "z".into() }), "y.png");
    }
}
