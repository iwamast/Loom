//! Projects whose folder was renamed or moved: what belongs to the user goes along. The data of the old place is copied
//! and stays as it is; only the cache, which can be made again, is really moved.
use crate::project::{canonical, is_key_of, key_of, lock, read_json, write_json};
use crate::whereabouts::{self, Id};
use crate::{Project, folder_name, outside};
use anyhow::{Context, Result};
use serde::{Deserialize, Serialize};
use serde_json::Value;
use std::path::{Path, PathBuf};
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};

/// Beside `pref`, so that it is never copied with it.
const RECORD: &str = "place.json";

#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
struct Record {
    root: PathBuf,
    /// Nothing where folders cannot be told apart for sure.
    id: Option<Id>,
    /// In milliseconds.
    opened: u64,
    /// The project went elsewhere, with a copy of this.
    left: bool,
}

/// Data of a project that could be the one of a folder.
#[derive(Clone, Debug, PartialEq)]
pub struct Heir {
    /// Where the project was.
    pub from: PathBuf,
    /// Files with tags and the like, and how many of them are in the folder.
    pub marked: usize,
    pub found: usize,
    /// The old place is still there.
    pub there: bool,
    /// The folder has data of its own, which would be laid aside.
    pub replaces: bool,
    opened: u64,
}

#[derive(Clone, Debug, PartialEq)]
pub enum Choice {
    /// Whatever is right, which may be a question.
    Look,
    /// It is a project of its own.
    Fresh,
    /// It is the one that was here.
    From(PathBuf),
}

/// What was taken over.
#[derive(Clone, Debug, PartialEq)]
pub struct Handed {
    pub from: PathBuf,
    /// Where the data went that was here before.
    pub aside: Option<PathBuf>,
}

#[derive(Debug)]
pub enum Arrival {
    /// The project, and where it was when the folder was looked for elsewhere.
    Open { project: Box<Project>, was: Option<PathBuf>, handed: Option<Handed> },
    Ask { root: PathBuf, heir: Heir },
    Missing,
}

fn now() -> u64 {
    SystemTime::now().duration_since(UNIX_EPOCH).map_or(0, |d| d.as_millis() as u64)
}

/// A folder that only changed between large and small letters has the same data.
fn same(a: &str, b: &str) -> bool {
    a.to_lowercase() == b.to_lowercase()
}

struct Homes<'a> {
    roaming: &'a Path,
    local: &'a Path,
}

impl Homes<'_> {
    fn record(&self, key: &str) -> Option<Record> {
        read_json(&self.roaming.join(key).join(RECORD)).ok().flatten()
    }

    fn pref(&self, key: &str) -> PathBuf {
        self.roaming.join(key).join("pref")
    }

    fn has_data(&self, key: &str) -> bool {
        std::fs::read_dir(self.pref(key)).is_ok_and(|d| d.flatten().any(|e| e.path().extension().is_some_and(|x| x == "json")))
    }

    fn write(&self, key: &str, r: &Record) -> Result<()> {
        write_json(&self.roaming.join(key).join(RECORD), r)
    }

    /// All projects with data whose place is known. Older versions left no records, but the list of projects, and
    /// notes in the caches.
    fn all(&self, listed: &[PathBuf]) -> Vec<(String, Record)> {
        let keys = std::fs::read_dir(self.roaming).into_iter().flatten().flatten().map(|e| e.file_name().to_string_lossy().into_owned());
        keys.filter(|k| self.has_data(k)).filter_map(|k| {
            let r = self.record(&k).filter(|r| is_key_of(&k, &r.root)).or_else(|| {
                let root = listed.iter().find(|r| is_key_of(&k, r)).cloned().or_else(|| crate::home::place_of(&self.local.join(&k).join("cache"), &k))?;
                Some(Record { root, ..Default::default() })
            })?;
            Some((k, r))
        }).collect()
    }

    fn weigh(&self, root: &Path, key: &str, r: &Record) -> Heir {
        let marked = crate::marks::paths(&self.pref(key).join("marks.json"));
        let found = marked.iter().filter(|m| root.join(m.replace('/', "\\")).exists()).count();
        Heir { from: r.root.clone(), marked: marked.len(), found, there: false, replaces: false, opened: r.opened }
    }

    /// A project that is gone from its place and looks like this one.
    fn likely(&self, root: &Path, listed: &[PathBuf]) -> Option<Heir> {
        let own = key_of(root);
        let name = folder_name(root).to_lowercase();
        let mut v: Vec<Heir> = self.all(listed).iter().filter(|(k, r)| !same(k, &own) && !r.left).map(|(k, r)| self.weigh(root, k, r)).filter(|h| h.found > 0 || folder_name(&h.from).to_lowercase() == name).collect();
        v.sort_by_key(|h| std::cmp::Reverse((h.found, h.opened)));
        // Last, as a drive that is not there can take long to say so.
        v.into_iter().find(|h| !h.from.is_dir())
    }

    /// Copies what belongs to the user, checks it, and only then lets it count. Whatever fails, both sides keep what they had.
    fn hand_over(&self, from: &Path, root: &Path, id: Option<Id>) -> Result<Option<Handed>> {
        let (old, new) = (key_of(from), key_of(root));
        if same(&old, &new) || !self.has_data(&old) {
            return Ok(None);
        }
        let dir = self.roaming.join(&new);
        let (stage, pref) = (dir.join(format!("pref.new-{}-{}", std::process::id(), now())), self.pref(&new));
        let done = (|| -> Result<Option<PathBuf>> {
            std::fs::create_dir_all(&stage)?;
            crate::home::copy_checked(&self.pref(&old), &stage)?;
            relocate_all(&stage, from, root)?;
            let mut aside = None;
            if pref.exists() {
                let to = (0..).map(|n| dir.join(if n == 0 { format!("pref.old-{}", now() / 1000) } else { format!("pref.old-{}-{n}", now() / 1000) })).find(|p| !p.exists()).unwrap();
                std::fs::rename(&pref, &to).with_context(|| format!("{} の名前を変えられません", pref.display()))?;
                aside = Some(to);
            }
            if let Err(e) = std::fs::rename(&stage, &pref) {
                if let Some(a) = &aside {
                    let _ = std::fs::rename(a, &pref);
                }
                return Err(e).with_context(|| format!("{} に置けません", pref.display()));
            }
            Ok(aside)
        })();
        if done.is_err() {
            // Made just now, by this very call.
            let _ = std::fs::remove_dir_all(&stage);
        }
        let aside = done.context("タグなどを引き継げませんでした。前のデータは、そのまま残っています")?;
        self.move_cache(&old, &new, root);
        self.write(&new, &Record { root: root.into(), id, opened: now(), left: false })?;
        let was = self.record(&old).unwrap_or(Record { root: from.into(), ..Default::default() });
        self.write(&old, &Record { left: true, ..was })?;
        Ok(Some(Handed { from: from.into(), aside }))
    }

    /// It can be made again, so nothing depends on this.
    fn move_cache(&self, old: &str, new: &str, root: &Path) {
        let (from, to) = (self.local.join(old).join("cache"), self.local.join(new).join("cache"));
        if !from.is_dir() || to.exists() || std::fs::create_dir_all(self.local.join(new)).is_err() {
            return;
        }
        // The one that has just been closed may still hold it.
        let since = Instant::now();
        while std::fs::rename(&from, &to).is_err() {
            if since.elapsed() > Duration::from_secs(2) {
                return;
            }
            std::thread::sleep(Duration::from_millis(20));
        }
        crate::home::write_place(&to, root);
    }

    fn moved_to(&self, root: &Path) -> Option<PathBuf> {
        let key = key_of(root);
        let id = self.record(&key)?.id?;
        whereabouts::find(&id, root).and_then(|p| canonical(&p).ok()).filter(|p| !same(&key_of(p), &key))
    }

    fn arrive(&self, root: &Path, choice: Choice, listed: &[PathBuf]) -> Result<Arrival> {
        let (mut root, mut was) = (root.to_path_buf(), None);
        if !root.exists() {
            let Some(to) = self.moved_to(&root) else { return Ok(Arrival::Missing) };
            was = Some(std::mem::replace(&mut root, to));
        }
        let root = canonical(&root)?;
        let key = key_of(&root);
        let (own, id) = (self.record(&key), whereabouts::id_of(&root));
        let usual = own.as_ref().is_some_and(|o| !o.left && o.id == id) && self.has_data(&key);
        let mut handed = None;
        if choice != Choice::Look || !usual {
            // Two windows may follow the same folder.
            let _lock = lock(&self.roaming.join(&key).join(RECORD))?;
            let own = self.record(&key);
            let (left, has) = (own.as_ref().filter(|o| o.left).map(|o| o.opened), self.has_data(&key));
            handed = match choice {
                Choice::From(from) => self.hand_over(&from, &root, id.clone())?,
                Choice::Fresh => None,
                Choice::Look => {
                    // The very same folder under another name. What is here is no obstacle if it is only what that one once left.
                    let same = id.as_ref().filter(|_| !has || left.is_some()).and_then(|i| {
                        self.all(listed).into_iter().filter(|(k, r)| !same(k, &key) && !r.left && r.id.as_ref() == Some(i) && left.is_none_or(|l| r.opened > l)).max_by_key(|x| x.1.opened)
                    });
                    match same.filter(|(_, r)| whereabouts::id_of(&r.root) != id) {
                        Some((_, r)) => self.hand_over(&r.root, &root, id.clone())?,
                        None if !has && own.is_none() => match self.likely(&root, listed) {
                            Some(heir) => return Ok(Arrival::Ask { root, heir }),
                            None => None,
                        },
                        None => None,
                    }
                }
            };
        }
        let project = Box::new(Project::open_in(&root, self.roaming, self.local)?);
        Ok(Arrival::Open { project, was, handed })
    }

    fn note(&self, p: &Project) -> Result<()> {
        let key = p.key();
        // With the question whether to look for an older one answered, too.
        self.write(&key, &Record { root: p.root.clone(), id: whereabouts::id_of(&p.root), opened: now(), left: false })
    }

    fn heirs(&self, root: &Path, listed: &[PathBuf]) -> Vec<Heir> {
        let own = key_of(root);
        let replaces = self.has_data(&own);
        let mut v: Vec<Heir> = self.all(listed).iter().filter(|(k, _)| !same(k, &own)).map(|(k, r)| {
            let h = self.weigh(root, k, r);
            Heir { there: h.from.is_dir(), replaces, ..h }
        }).collect();
        v.sort_by_key(|h| (h.there, std::cmp::Reverse((h.found, h.opened))));
        v
    }
}

fn homes<R>(f: impl FnOnce(Homes) -> R) -> Result<R> {
    let (roaming, local) = crate::data_roots()?;
    Ok(f(Homes { roaming: &roaming, local: &local }))
}

/// Opens the project in this folder, or where that folder is now. `listed`: the known projects. Can take long.
pub fn arrive(root: &Path, choice: Choice, listed: &[PathBuf]) -> Result<Arrival> {
    homes(|h| h.arrive(root, choice, listed))?
}

/// Where the folder of a project is now, if it is not there any more.
pub fn moved_to(root: &Path) -> Option<PathBuf> {
    homes(|h| (!root.exists()).then(|| h.moved_to(root)).flatten()).ok().flatten()
}

/// Remembers the folder of an open project, to know it again.
pub fn note(p: &Project) -> Result<()> {
    homes(|h| h.note(p))?
}

/// Everything that the project at `root` could take over, what is most likely first.
pub fn heirs(root: &Path, listed: &[PathBuf]) -> Vec<Heir> {
    homes(|h| h.heirs(root, listed)).unwrap_or_default()
}

/// The same for the project that was at `from`. None if there is nothing of it.
pub fn weigh(root: &Path, from: &Path) -> Option<Heir> {
    let root = canonical(root).ok()?;
    homes(|h| h.heirs(&root, &[from.to_path_buf()]).into_iter().find(|x| same(&key_of(&x.from), &key_of(from)))).ok().flatten()
}

/// `p` if it lies in `old`, or is it, as it is called in `new`.
fn relocate(p: &str, old: &str, new: &str) -> Option<String> {
    let same = |a: u8, b: u8| a.eq_ignore_ascii_case(&b) || matches!((a, b), (b'/' | b'\\', b'/' | b'\\'));
    let old = old.trim_end_matches(['/', '\\']);
    let (head, rest) = p.split_at_checked(old.len())?;
    if !head.bytes().zip(old.bytes()).all(|(a, b)| same(a, b)) || !(rest.is_empty() || rest.starts_with(['/', '\\'])) {
        return None;
    }
    let new = new.trim_end_matches(['/', '\\']);
    Some(format!("{}{rest}", if p.contains('/') { new.replace('\\', "/") } else { new.to_string() }))
}

fn relocate_in(v: &mut Value, old: &str, new: &str) -> usize {
    let change = |s: &str| outside(&s.replace('\\', "/")).then(|| relocate(s, old, new)).flatten();
    match v {
        Value::String(s) => change(s).map_or(0, |n| {
            *s = n;
            1
        }),
        Value::Array(v) => v.iter_mut().map(|v| relocate_in(v, old, new)).sum(),
        Value::Object(m) => {
            let mut n = m.values_mut().map(|v| relocate_in(v, old, new)).sum();
            for (k, to) in m.keys().filter_map(|k| Some((k.clone(), change(k)?))).collect::<Vec<_>>() {
                let v = m.remove(&k).unwrap();
                m.insert(to, v);
                n += 1;
            }
            n
        }
        _ => 0,
    }
}

/// Almost everything is kept relative to the root. Whole paths into the old folder would lead nowhere.
fn relocate_all(dir: &Path, old: &Path, new: &Path) -> Result<()> {
    let (old, new) = (old.to_string_lossy(), new.to_string_lossy());
    for e in std::fs::read_dir(dir)?.flatten().map(|e| e.path()).filter(|p| p.extension().is_some_and(|x| x == "json")) {
        // One that cannot be read is left to who knows more about it.
        if let Ok(Some(mut v)) = read_json::<Value>(&e) {
            if relocate_in(&mut v, &old, &new) > 0 {
                write_json(&e, &v)?;
            }
        }
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::fs;

    struct T {
        d: tempfile::TempDir,
        at: PathBuf,
    }

    fn setup() -> T {
        let d = tempfile::tempdir().unwrap();
        let at = canonical(d.path()).unwrap();
        T { at, d }
    }

    impl T {
        fn homes(&self) -> (PathBuf, PathBuf) {
            (self.at.join("Roaming"), self.at.join("Local"))
        }
        fn make(&self, rel: &str) -> PathBuf {
            let p = self.at.join(rel.replace('/', "\\"));
            fs::create_dir_all(p.join("Tex")).unwrap();
            fs::write(p.join("Tex/a.png"), "a").unwrap();
            p
        }
        fn go(&self, root: &Path, c: Choice, listed: &[PathBuf]) -> Arrival {
            let (r, l) = self.homes();
            Homes { roaming: &r, local: &l }.arrive(root, c, listed).unwrap()
        }
        /// Opens it as the app does.
        fn open(&self, root: &Path) -> (Project, Option<Handed>) {
            let (r, l) = self.homes();
            match self.go(root, Choice::Look, &[]) {
                Arrival::Open { project, handed, .. } => {
                    Homes { roaming: &r, local: &l }.note(&project).unwrap();
                    std::thread::sleep(Duration::from_millis(3));
                    (*project, handed)
                }
                x => panic!("{x:?}"),
            }
        }
        fn tag(&self, p: &Project, tag: &str) {
            write_json(&p.pref_dir.join("marks.json"), &serde_json::json!({"version": 1, "items": {"Tex/a.png": {"tags": [tag]}, "Tex/gone.png": {"tags": [tag]}}, "favorites": [{"path": "Tex"}, {"path": "X:/away"}]})).unwrap();
        }
    }

    fn tags(p: &Project) -> String {
        let v: Value = read_json(&p.pref_dir.join("marks.json")).unwrap().unwrap_or_default();
        v["items"]["Tex/a.png"]["tags"][0].as_str().unwrap_or_default().into()
    }

    #[test]
    fn a_renamed_folder_keeps_its_tags() {
        let t = setup();
        let a = t.make("Work/Rock");
        let (p, h) = t.open(&a);
        assert!(h.is_none());
        t.tag(&p, "stone");
        fs::write(p.cache_dir.join("thumbs/x.jpg"), "x").unwrap();
        write_json(&p.pref_dir.join("external.json"), &serde_json::json!({"version": 1, "dirs": ["X:/Lib", a.join("In").to_string_lossy().replace('\\', "/"), format!("{}2/No", a.display())]})).unwrap();
        // The folder above, too: looked for under its old name, and opened under the new one.
        fs::rename(t.at.join("Work"), t.at.join("Work2")).unwrap();
        let b = t.at.join("Work2").join("石");
        fs::rename(t.at.join("Work2/Rock"), &b).unwrap();
        let Arrival::Open { project: q, was, handed } = t.go(&a, Choice::Look, &[]) else { panic!() };
        assert_eq!((q.root.clone(), was, handed), (b.clone(), Some(a.clone()), Some(Handed { from: a.clone(), aside: None })));
        assert_eq!((tags(&q), tags(&p)), ("stone".into(), "stone".into()), "the old data stays");
        assert!(q.cache_dir.join("thumbs/x.jpg").exists() && !p.cache_dir.exists());
        let ext: Value = read_json(&q.pref_dir.join("external.json")).unwrap().unwrap();
        assert_eq!(ext["dirs"], serde_json::json!(["X:/Lib", b.join("In").to_string_lossy().replace('\\', "/"), format!("{}2/No", a.display())]));
        // Once is enough.
        t.tag(&q, "granite");
        assert_eq!((t.open(&b).1, tags(&q)), (None, "granite".into()));
        // Large and small letters make no other project.
        let up = b.with_file_name("石A");
        fs::rename(&b, &up).unwrap();
        t.open(&up);
        let low = b.with_file_name("石a");
        fs::rename(&up, &low).unwrap();
        let (p2, h) = t.open(&low);
        assert_eq!((h, tags(&p2)), (None, "granite".into()));
        let b = low;
        // Back to the first name: what was left there is no newer data, but it is not thrown away.
        fs::create_dir_all(t.at.join("Work")).unwrap();
        fs::rename(&b, &a).unwrap();
        let (r, h) = t.open(&a);
        let aside = h.unwrap().aside.unwrap();
        assert_eq!(tags(&r), "granite");
        assert!(fs::read_to_string(aside.join("marks.json")).unwrap().contains("stone"));
        drop(t.d);
    }

    #[test]
    fn a_copy_is_another_project() {
        let t = setup();
        let a = t.make("Rock");
        let (p, _) = t.open(&a);
        t.tag(&p, "stone");
        let b = t.make("Copy/Rock");
        let (q, h) = t.open(&b);
        assert_eq!((h, tags(&q)), (None, String::new()));
        // Two with data of their own are never mixed, even if one takes the place of the other.
        t.tag(&q, "copy");
        fs::rename(&a, t.at.join("Aside")).unwrap();
        fs::rename(&b, &a).unwrap();
        assert_eq!((t.open(&a).1, tags(&p)), (None, "stone".into()));
        // The other one has lost its number to the newcomer: a question, and no guess.
        assert!(matches!(t.go(&t.at.join("Aside"), Choice::Look, &[]), Arrival::Ask { .. }));
    }

    #[test]
    fn another_drive_is_a_question() {
        let t = setup();
        let a = t.make("Old/Rock");
        let (p, _) = t.open(&a);
        t.tag(&p, "stone");
        // A copy with the first one gone is what Windows makes of a move to another drive.
        let b = t.make("New/Rock2");
        fs::remove_dir_all(t.at.join("Old")).unwrap();
        let Arrival::Ask { root, heir } = t.go(&b, Choice::Look, &[]) else { panic!() };
        assert_eq!((root, heir.from.clone(), heir.marked, heir.found, heir.replaces), (b.clone(), a.clone(), 3, 2, false));
        assert!(!t.homes().0.join(key_of(&b)).join("pref").exists(), "nothing happens before the answer");
        // No: and it is not asked again.
        let Arrival::Open { project: q, handed: None, .. } = t.go(&b, Choice::Fresh, &[]) else { panic!() };
        let (r, l) = t.homes();
        let h = Homes { roaming: &r, local: &l };
        h.note(&q).unwrap();
        assert_eq!(t.open(&b).1, None);
        t.tag(&q, "new");
        // Later after all: what was there since is laid aside.
        let all = h.heirs(&b, &[]);
        assert!(all.len() == 1 && all[0].replaces && !all[0].there);
        let Arrival::Open { project: q, handed: Some(x), .. } = t.go(&b, Choice::From(a.clone()), &[]) else { panic!() };
        assert_eq!((tags(&q), tags(&p), x.from), ("stone".into(), "stone".into(), a.clone()));
        assert!(fs::read_to_string(x.aside.unwrap().join("marks.json")).unwrap().contains("new"));
        assert!(matches!(t.go(&a, Choice::Look, &[]), Arrival::Missing));
    }

    #[test]
    fn projects_of_older_versions_and_reused_numbers() {
        let t = setup();
        let a = t.make("Rock");
        let (p, _) = t.open(&a);
        t.tag(&p, "stone");
        let record = p.pref_dir.with_file_name(RECORD);
        let was: Record = read_json(&record).unwrap().unwrap();
        let b = t.at.join("Moved");
        fs::rename(&a, &b).unwrap();
        // The same number, but made at another time: that is not proof enough to go without asking.
        write_json(&record, &Record { id: was.id.map(|i| Id { made: i.made - 1, ..i }), ..was }).unwrap();
        assert!(matches!(t.go(&a, Choice::Look, &[]), Arrival::Missing));
        assert!(matches!(t.go(&b, Choice::Look, &[]), Arrival::Ask { .. }));
        // No record at all: known from the list, or from the note in the cache.
        fs::remove_file(&record).unwrap();
        assert!(matches!(t.go(&b, Choice::Look, &[]), Arrival::Ask { .. }));
        fs::remove_dir_all(&p.cache_dir).unwrap();
        assert!(matches!(t.go(&b, Choice::Look, std::slice::from_ref(&a)), Arrival::Ask { .. }));
        assert!(matches!(t.go(&b, Choice::Look, &[]), Arrival::Open { handed: None, .. }));
    }

    #[test]
    fn what_fails_can_be_tried_again() {
        let t = setup();
        let a = t.make("Rock");
        let (p, _) = t.open(&a);
        t.tag(&p, "stone");
        let b = t.at.join("Moved");
        fs::rename(&a, &b).unwrap();
        let (r, l) = t.homes();
        let h = Homes { roaming: &r, local: &l };
        // One of the files cannot be read.
        use std::os::windows::fs::OpenOptionsExt;
        let held = fs::OpenOptions::new().read(true).write(true).share_mode(0).open(p.pref_dir.join("marks.json")).unwrap();
        assert!(h.arrive(&b, Choice::Look, &[]).is_err());
        drop(held);
        let dir = r.join(key_of(&b));
        assert_eq!(fs::read_dir(&dir).unwrap().count(), 0, "nothing half made is left");
        // What is there cannot be laid aside.
        fs::create_dir_all(dir.join("pref")).unwrap();
        fs::write(dir.join("pref/marks.json"), "mine").unwrap();
        let held = fs::File::open(dir.join("pref/marks.json")).unwrap();
        assert!(h.arrive(&b, Choice::From(a.clone()), &[]).is_err());
        assert_eq!((fs::read_to_string(dir.join("pref/marks.json")).unwrap(), tags(&p)), ("mine".into(), "stone".into()));
        drop(held);
        // A cache that is in use is no reason to fail.
        let held = fs::File::create(p.cache_dir.join("catalog.db")).unwrap();
        let Arrival::Open { project: q, handed: Some(x), .. } = h.arrive(&b, Choice::From(a.clone()), &[]).unwrap() else { panic!() };
        assert!(tags(&q) == "stone" && x.aside.is_some() && p.cache_dir.exists() && q.cache_dir.exists());
        drop(held);
    }

    #[test]
    fn whole_paths() {
        let r = |p: &str| relocate(p, r"D:\Old\Rock", r"E:\New");
        assert_eq!(r("d:/old/rock/a b.png").as_deref(), Some("E:/New/a b.png"));
        assert_eq!(r(r"D:\Old\Rock").as_deref(), Some(r"E:\New"));
        assert!(r("D:/Old/Rocks/a").is_none() && r("D:/Old").is_none() && r("Old/Rock").is_none() && r("日本語の名前あ").is_none());
    }
}
