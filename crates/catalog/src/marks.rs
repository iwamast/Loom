//! Tags and favourites: the only data here that cannot be made again, so it is written with care.
use crate::project::{outside, lock, read_json, write_json};
use crate::{Entry, Kind, Project};
use anyhow::{Context, Result, bail};
use serde::{Deserialize, Serialize};
use std::collections::{BTreeMap, BTreeSet, HashMap};
use std::path::{Path, PathBuf};
use std::time::SystemTime;

const VERSION: u32 = 1;

/// Size and time of a file when last seen: finds it again after a move that went unnoticed.
pub(crate) type Print = Option<(u64, i64)>;

#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
struct Item {
    tags: BTreeSet<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    print: Print,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Favorite {
    pub path: String,
    /// Shown instead of the file name.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub name: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    print: Print,
    /// A file outside of the project. It has no print: earlier versions would take a copy in the project for it.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    far_file: bool,
}

impl Favorite {
    fn new(e: &Entry, name: Option<String>) -> Self {
        let mut f = Self { path: e.rel.clone(), name, print: print(e), far_file: false };
        f.settle();
        f
    }

    /// After its path changed.
    fn settle(&mut self) {
        if outside(&self.path) {
            (self.far_file, self.print) = (self.is_file(), None);
        } else if self.print.is_some() {
            self.far_file = false;
        }
    }

    pub fn label(&self) -> &str {
        self.name.as_deref().unwrap_or(self.path.rsplit('/').next().unwrap())
    }

    pub fn is_file(&self) -> bool {
        self.print.is_some() || self.far_file
    }
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(default)]
struct Data {
    version: u32,
    /// Paths relative to the root. Those of vanished files stay: the file may come back.
    items: BTreeMap<String, Item>,
    favorites: Vec<Favorite>,
}

impl Default for Data {
    fn default() -> Self {
        Self { version: VERSION, items: BTreeMap::new(), favorites: vec![] }
    }
}

pub(crate) type Stamp = Option<(SystemTime, u64)>;

/// Per-user marks of one project (`pref/marks.json`). Every edit is on disk when the call returns.
#[derive(Default)]
pub struct Marks {
    file: PathBuf,
    data: Data,
    all: BTreeSet<String>,
    stamp: Stamp,
    backed_up: bool,
    /// Why the file must not be written.
    locked: Option<String>,
    /// Marks of things in the recycle bin, by their place there, until the app closes.
    binned: HashMap<PathBuf, Binned>,
}

/// What a file operation of the app itself did. Paths are relative to the root, or as `outside` tells.
#[derive(Clone, Debug, PartialEq)]
pub enum Done {
    Moved(String, String),
    Binned(String, PathBuf),
    Restored(PathBuf, String),
}

/// What renaming a tag changed, to take it back.
#[derive(Clone, Debug, PartialEq)]
pub struct Retag {
    pub from: String,
    pub to: String,
    /// The files that had it, and whether they had the new one as well.
    had: Vec<(String, bool)>,
}

impl Retag {
    pub fn files(&self) -> usize {
        self.had.len()
    }
}

/// The marks of a file or of everything in a folder; paths start behind its own.
#[derive(Clone, Debug, Default)]
struct Shot {
    items: BTreeMap<String, Item>,
    favorites: Vec<Favorite>,
}

#[derive(Default)]
struct Binned {
    rel: String,
    shot: Shot,
    /// What took its place, as it was before: it wears the marks of both.
    successor: Option<Shot>,
    /// Where the successor went back to.
    back: Option<String>,
}

/// `p` below `dir`, or `dir` itself: what follows it.
pub(crate) fn below<'a>(p: &'a str, dir: &str) -> Option<&'a str> {
    p.strip_prefix(dir).filter(|r| r.is_empty() || r.starts_with('/'))
}

pub(crate) fn stamp(p: &Path) -> Stamp {
    let m = std::fs::metadata(p).ok()?;
    Some((m.modified().ok()?, m.len()))
}

pub(crate) fn print(e: &Entry) -> Print {
    (e.kind != Kind::Dir).then_some((e.size, e.mtime))
}

/// Moves a damaged file out of the way (never deletes it) and falls back to the last backup.
fn read(file: &Path) -> Result<(Data, Option<String>)> {
    let bytes = match std::fs::read(file) {
        Ok(b) => b,
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => return Ok((Data::default(), None)),
        Err(e) => return Err(e).context("タグとお気に入りを読めません"),
    };
    #[derive(Deserialize)]
    struct Version {
        version: u32,
    }
    let bytes = bytes.strip_prefix(b"\xef\xbb\xbf").unwrap_or(&bytes);
    if serde_json::from_slice::<Version>(bytes).is_ok_and(|v| v.version > VERSION) {
        bail!("タグとお気に入りは、新しい版の Loom で保存されています");
    }
    if let Ok(d) = serde_json::from_slice(bytes) {
        return Ok((d, None));
    }
    let secs = SystemTime::now().duration_since(std::time::UNIX_EPOCH).map_or(0, |d| d.as_secs());
    let aside = file.with_file_name(format!("marks.broken-{secs}.json"));
    std::fs::rename(file, &aside).context("壊れたタグのファイルを退避できません")?;
    let backup: Option<Data> = read_json(&backup(file)).ok().flatten();
    let what = if backup.is_some() { "前回の控えから戻しました" } else { "控えがないため空から始めます" };
    let note = format!("タグとお気に入りのファイルが壊れていました。{what}（元のファイル: {}）", aside.display());
    Ok((backup.unwrap_or_default(), Some(note)))
}

/// Everything in the project that has tags or is a favourite, for a file that nobody else is at work with.
pub(crate) fn paths(file: &Path) -> BTreeSet<String> {
    let d: Data = read_json(file).ok().flatten().unwrap_or_default();
    d.items.into_keys().chain(d.favorites.into_iter().map(|f| f.path)).filter(|p| !outside(p)).collect()
}

fn backup(file: &Path) -> PathBuf {
    file.with_file_name("marks.bak.json")
}

impl Marks {
    /// Also returns a message for the user when something was wrong with the file.
    pub fn load(p: &Project) -> (Self, Option<String>) {
        let mut m = Self { file: p.pref_dir.join("marks.json"), ..Default::default() };
        let note = match m.reload() {
            Ok(note) => note,
            Err(e) => {
                m.locked = Some(format!("{e:#}"));
                m.locked.clone()
            }
        };
        (m, note)
    }

    fn reload(&mut self) -> Result<Option<String>> {
        let s = stamp(&self.file);
        let (data, note) = read(&self.file)?;
        (self.data, self.stamp) = (data, if note.is_some() { None } else { s });
        self.collect();
        Ok(note)
    }

    fn collect(&mut self) {
        self.all = self.data.items.values().flat_map(|i| i.tags.iter().cloned()).collect();
    }

    /// `f` tells whether it changed anything.
    fn edit(&mut self, f: impl FnOnce(&mut Data) -> bool) -> Result<bool> {
        if let Some(l) = &self.locked {
            bail!("{l}");
        }
        let _lock = lock(&self.file)?;
        // Another window may have written in the meantime.
        if stamp(&self.file) != self.stamp {
            self.reload()?;
        }
        if !f(&mut self.data) {
            return Ok(false);
        }
        self.data.items.retain(|_, i| !i.tags.is_empty());
        self.collect();
        if !self.backed_up && self.stamp.is_some() {
            std::fs::copy(&self.file, backup(&self.file)).context("タグの控えを作れません")?;
        }
        self.backed_up = true;
        write_json(&self.file, &self.data).context("タグとお気に入りを保存できません")?;
        self.stamp = stamp(&self.file);
        Ok(true)
    }

    /// All tags in use.
    pub fn all_tags(&self) -> &BTreeSet<String> {
        &self.all
    }

    pub fn tags(&self, rel: &str) -> impl Iterator<Item = &str> {
        self.data.items.get(rel).into_iter().flat_map(|i| i.tags.iter().map(String::as_str))
    }

    /// How many files have it.
    pub fn count(&self, tag: &str) -> usize {
        self.data.items.values().filter(|i| i.tags.contains(tag)).count()
    }

    pub fn has_tag(&self, rel: &str, tag: &str) -> bool {
        self.data.items.get(rel).is_some_and(|i| i.tags.contains(tag))
    }

    pub fn favorites(&self) -> &[Favorite] {
        &self.data.favorites
    }

    pub fn is_favorite(&self, rel: &str) -> bool {
        self.data.favorites.iter().any(|f| f.path == rel)
    }

    pub fn add_tag(&mut self, to: &[Entry], tag: &str) -> Result<bool> {
        let tag = tag.split_whitespace().collect::<Vec<_>>().join(" ");
        if tag.is_empty() {
            return Ok(false);
        }
        // `Rock` and `rock` are one tag: the spelling that came first wins.
        let same = self.all.iter().find(|t| t.to_lowercase() == tag.to_lowercase());
        let tag = same.cloned().unwrap_or(tag);
        self.edit(|d| {
            let mut changed = false;
            for e in to {
                let i = d.items.entry(e.rel.clone()).or_default();
                i.print = print(e);
                changed |= i.tags.insert(tag.clone());
            }
            changed
        })
    }

    pub fn remove_tag(&mut self, from: &[Entry], tag: &str) -> Result<bool> {
        self.edit(|d| from.iter().fold(false, |c, e| d.items.get_mut(&e.rel).is_some_and(|i| i.tags.remove(tag)) || c))
    }

    /// Gives every file with `from` the tag `to` instead, which may exist already.
    pub fn rename_tag(&mut self, from: &str, to: &str) -> Result<Option<Retag>> {
        let to = to.split_whitespace().collect::<Vec<_>>().join(" ");
        let mut r = None;
        let all = &mut r;
        self.edit(|d| {
            // As when adding: the spelling that is there wins.
            let same = d.items.values().flat_map(|i| &i.tags).find(|t| *t != from && t.to_lowercase() == to.to_lowercase()).cloned();
            let to = same.unwrap_or(to);
            if to.is_empty() || to == from {
                return false;
            }
            let mut had = vec![];
            for (rel, i) in &mut d.items {
                if i.tags.remove(from) {
                    had.push((rel.clone(), !i.tags.insert(to.clone())));
                }
            }
            let any = !had.is_empty();
            *all = any.then(|| Retag { from: from.into(), to, had });
            any
        })?;
        Ok(r)
    }

    /// Returns how many files could not be found again.
    pub fn undo_rename_tag(&mut self, r: &Retag) -> Result<usize> {
        let mut lost = 0;
        self.edit(|d| {
            for (rel, both) in &r.had {
                match d.items.get_mut(rel).filter(|i| i.tags.contains(&r.to)) {
                    Some(i) => {
                        i.tags.insert(r.from.clone());
                        if !both {
                            i.tags.remove(&r.to);
                        }
                    }
                    None => lost += 1,
                }
            }
            lost < r.had.len()
        })?;
        Ok(lost)
    }

    /// Puts a favourite before the one that is now at place `to`, or last.
    pub fn move_favorite(&mut self, path: &str, to: usize) -> Result<bool> {
        self.edit(|d| {
            let Some(i) = d.favorites.iter().position(|f| f.path == path) else { return false };
            let to = if to > i { to - 1 } else { to }.min(d.favorites.len() - 1);
            let f = d.favorites.remove(i);
            d.favorites.insert(to, f);
            to != i
        })
    }

    /// Points a favourite at another file or folder. It keeps its place and the name given to it.
    pub fn repoint_favorite(&mut self, path: &str, to: &Entry) -> Result<bool> {
        if self.is_favorite(&to.rel) {
            bail!("「{}」はすでにお気に入りにあります", to.name());
        }
        self.edit(|d| {
            let Some(f) = d.favorites.iter_mut().find(|f| f.path == path) else { return false };
            *f = Favorite::new(to, f.name.take());
            true
        })
    }

    pub fn set_favorite(&mut self, of: &[Entry], on: bool) -> Result<bool> {
        self.edit(|d| {
            let before = d.favorites.len();
            if on {
                for e in of {
                    if !d.favorites.iter().any(|f| f.path == e.rel) {
                        d.favorites.push(Favorite::new(e, None));
                    }
                }
            } else {
                d.favorites.retain(|f| !of.iter().any(|e| e.rel == f.path));
            }
            d.favorites.len() != before
        })
    }

    pub fn remove_favorites(&mut self, paths: &[String]) -> Result<bool> {
        self.edit(|d| {
            let before = d.favorites.len();
            d.favorites.retain(|f| !paths.contains(&f.path));
            d.favorites.len() != before
        })
    }

    /// An empty name, or the file's own, goes back to the file name.
    pub fn rename_favorite(&mut self, path: &str, name: &str) -> Result<bool> {
        let name = name.trim();
        self.edit(|d| {
            let Some(f) = d.favorites.iter_mut().find(|f| f.path == path) else { return false };
            let own = f.path.rsplit('/').next().unwrap();
            let new = (!name.is_empty() && name != own).then(|| name.to_string());
            std::mem::replace(&mut f.name, new.clone()) != new
        })
    }

    /// Follows operations of the app itself exactly, even when names are swapped or files are identical.
    pub fn apply(&mut self, done: &[Done]) -> Result<bool> {
        let mut binned = std::mem::take(&mut self.binned);
        let r = self.edit(|d| {
            let old = d.clone();
            for x in done {
                match x {
                    Done::Moved(a, b) => {
                        for x in binned.values_mut() {
                            if x.rel == *b && x.successor.is_none() {
                                x.successor = Some(d.shot(a));
                            } else if x.rel == *a && x.successor.is_some() {
                                x.back = Some(b.clone());
                            }
                        }
                        d.relocate(a, b);
                    }
                    // The marks stay at the path too: Explorer may bring the file back.
                    Done::Binned(rel, at) => drop(binned.insert(at.clone(), Binned { rel: rel.clone(), shot: d.shot(rel), ..Default::default() })),
                    Done::Restored(at, _) => {
                        if let Some(x) = binned.remove(at) {
                            d.restore(x);
                        }
                    }
                }
            }
            *d != old
        });
        self.binned = binned;
        r
    }

    /// Takes marks along when files moved.
    pub fn follow(&mut self, t: &Trail) -> Result<bool> {
        if self.data.items.is_empty() && self.data.favorites.is_empty() {
            return Ok(false);
        }
        self.edit(|d| d.follow(t))
    }
}

/// Where things went. Made once for each change, and asked by everything that points at files.
pub struct Trail<'a> {
    known: HashMap<&'a str, &'a str>,
    fresh: HashMap<&'a str, &'a Entry>,
    by_print: HashMap<(u64, i64), Vec<&'a Entry>>,
    all: &'a BTreeMap<String, Entry>,
}

impl<'a> Trail<'a> {
    /// `all` is the catalog after the change.
    pub fn new(moved: &'a [(String, String)], fresh: &'a [Entry], all: &'a BTreeMap<String, Entry>) -> Self {
        let mut by_print: HashMap<(u64, i64), Vec<&Entry>> = HashMap::new();
        for e in fresh {
            if let Some(p) = print(e) {
                by_print.entry(p).or_default().push(e);
            }
        }
        let known = moved.iter().map(|(a, b)| (a.as_str(), b.as_str())).collect();
        Self { known, fresh: fresh.iter().map(|e| (e.rel.as_str(), e)).collect(), by_print, all }
    }

    pub(crate) fn fresh(&self, rel: &str) -> Option<&Entry> {
        self.fresh.get(rel).copied()
    }

    /// The new place of what is gone from `rel`. `taken` tells which places are pointed at already.
    pub(crate) fn find(&self, rel: &str, print: Print, mut taken: impl FnMut(&str) -> bool) -> Option<String> {
        // What lies elsewhere is no part of the catalog: a file of the same size and time is a copy, not the thing.
        if rel.is_empty() || outside(rel) || self.all.contains_key(rel) {
            return None;
        }
        if let Some(n) = self.known.get(rel) {
            return Some(n.to_string());
        }
        // Inside a folder that moved.
        for (i, _) in rel.rmatch_indices('/') {
            if let Some(n) = self.known.get(&rel[..i]) {
                let n = format!("{n}{}", &rel[i..]);
                if self.all.contains_key(&n) {
                    return Some(n);
                }
            }
        }
        // Vanished earlier than its new place showed up.
        let name = rel.rsplit('/').next().unwrap();
        let ext = |n: &str| n.rsplit_once('.').map(|x| x.1.to_lowercase());
        let mut c = self.by_print.get(&print?)?.clone();
        c.retain(|e| ext(e.name()) == ext(name) && !taken(&e.rel));
        if c.len() > 1 {
            c.retain(|e| e.name() == name);
        }
        if let [e] = c[..] { Some(e.rel.clone()) } else { None }
    }
}

impl Data {
    fn shot(&self, rel: &str) -> Shot {
        Shot {
            items: self.items.range(rel.to_string()..).take_while(|(k, _)| k.starts_with(rel)).filter_map(|(k, i)| Some((below(k, rel)?.to_string(), i.clone()))).collect(),
            favorites: self.favorites.iter().filter_map(|f| Some(Favorite { path: below(&f.path, rel)?.to_string(), ..f.clone() })).collect(),
        }
    }

    fn relocate(&mut self, a: &str, b: &str) {
        // Tags end at the border of the project: they wait where the file was, should it come back.
        for (k, i) in self.shot(a).items.into_iter().filter(|_| !outside(b)) {
            self.items.remove(&format!("{a}{k}"));
            let at = self.items.entry(format!("{b}{k}")).or_default();
            at.tags.extend(i.tags);
            at.print = i.print;
        }
        for f in &mut self.favorites {
            if let Some(k) = below(&f.path, a) {
                f.path = format!("{b}{k}");
                f.settle();
            }
        }
        let mut seen = BTreeSet::new();
        self.favorites.retain(|f| seen.insert(f.path.clone()));
    }

    fn restore(&mut self, x: Binned) {
        // What replaced it gives back the marks that were not its own.
        if let (Some(own), Some(at)) = (&x.successor, &x.back) {
            for (k, i) in &x.shot.items {
                let mine = own.items.get(k);
                if let Some(now) = self.items.get_mut(&format!("{at}{k}")) {
                    now.tags.retain(|t| !i.tags.contains(t) || mine.is_some_and(|m| m.tags.contains(t)));
                }
            }
            for f in x.shot.favorites.iter().filter(|f| !own.favorites.iter().any(|o| o.path == f.path)) {
                self.favorites.retain(|n| below(&n.path, at) != Some(&f.path));
            }
        }
        for (k, i) in x.shot.items {
            self.items.insert(format!("{}{k}", x.rel), i);
        }
        for f in x.shot.favorites {
            let path = format!("{}{}", x.rel, f.path);
            if !self.favorites.iter().any(|n| n.path == path) {
                self.favorites.push(Favorite { path, ..f });
            }
        }
    }

    fn follow(&mut self, t: &Trail) -> bool {
        let taken = |d: &Self, r: &str| d.items.contains_key(r) || d.favorites.iter().any(|f| f.path == r);
        let old = self.clone();
        let mut go: BTreeMap<String, String> = BTreeMap::new();
        let paths = self.items.iter().map(|(r, i)| (r, i.print)).chain(self.favorites.iter().map(|f| (&f.path, f.print)));
        for (rel, print) in paths {
            if let Some(n) = t.find(rel, print, |r| taken(self, r)) {
                go.insert(rel.clone(), n);
            }
        }
        // Take all out before putting any back: files may have swapped names.
        let taken: Vec<_> = go.iter().filter_map(|(a, b)| Some((b.clone(), self.items.remove(a)?))).collect();
        for (to, i) in taken {
            let at = self.items.entry(to).or_default();
            at.tags.extend(i.tags);
            at.print = i.print;
        }
        for f in &mut self.favorites {
            if let Some(n) = go.get(&f.path) {
                f.path = n.clone();
            }
        }
        let mut seen = BTreeSet::new();
        self.favorites.retain(|f| seen.insert(f.path.clone()));
        for e in t.fresh.values() {
            if let Some(i) = self.items.get_mut(&e.rel) {
                i.print = print(e);
            }
            for f in self.favorites.iter_mut().filter(|f| f.path == e.rel) {
                (f.print, f.far_file) = (print(e), false);
            }
        }
        *self != old
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::Catalog;
    use std::fs;

    struct T {
        _tmp: tempfile::TempDir,
        p: Project,
        c: Catalog,
        m: Marks,
    }

    fn setup() -> T {
        let tmp = tempfile::tempdir().unwrap();
        let root = tmp.path().join("Proj");
        fs::create_dir_all(root.join("Tex/Sub")).unwrap();
        fs::create_dir_all(root.join("Empty/In")).unwrap();
        for (f, t) in [("Tex/a.png", "aaa"), ("Tex/b.png", "bbbb"), ("Tex/Sub/c.fbx", "c")] {
            fs::write(root.join(f), t).unwrap();
        }
        let p = Project::open_in(&root, &tmp.path().join("R"), &tmp.path().join("L")).unwrap();
        let mut c = Catalog::open(&p).unwrap();
        c.sync_all().unwrap();
        let (m, note) = Marks::load(&p);
        assert!(note.is_none());
        T { _tmp: tmp, p, c, m }
    }

    impl T {
        fn e(&self, rels: &[&str]) -> Vec<Entry> {
            rels.iter().map(|r| self.c.entries()[*r].clone()).collect()
        }
        fn mv(&self, a: &str, b: &str) {
            fs::rename(self.p.abs(a), self.p.abs(b)).unwrap();
        }
        fn sync(&mut self) {
            let d = self.c.sync_all().unwrap();
            self.m.follow(&Trail::new(&d.moved, &d.upserted, self.c.entries())).unwrap();
        }
        fn tags(&self, r: &str) -> Vec<&str> {
            self.m.tags(r).collect()
        }
        fn favs(&self) -> Vec<(&str, &str)> {
            self.m.favorites().iter().map(|f| (f.path.as_str(), f.label())).collect()
        }
    }

    #[test]
    fn edits_survive_reopening() {
        let mut t = setup();
        let both = t.e(&["Tex/a.png", "Tex/b.png"]);
        assert!(t.m.add_tag(&both, " 岩  場 ").unwrap());
        assert!(t.m.add_tag(&both[..1], "Rock").unwrap());
        assert!(t.m.add_tag(&both, "rock").unwrap());
        assert!(!t.m.add_tag(&both, "ROCK").unwrap());
        assert!(t.m.remove_tag(&both, "岩 場").unwrap());
        t.m.set_favorite(&t.c.entries().values().filter(|e| e.rel == "Tex" || e.rel == "Tex/b.png").cloned().collect::<Vec<_>>(), true).unwrap();
        t.m.rename_favorite("Tex", " 素材 ").unwrap();
        t.m = Marks::load(&t.p).0;
        assert_eq!(t.tags("Tex/a.png"), ["Rock"]);
        assert_eq!(t.m.all_tags().iter().collect::<Vec<_>>(), ["Rock"]);
        assert_eq!(t.favs(), [("Tex", "素材"), ("Tex/b.png", "b.png")]);
        t.m.rename_favorite("Tex", "").unwrap();
        t.m.remove_favorites(&["Tex/b.png".into()]).unwrap();
        assert_eq!(t.favs(), [("Tex", "Tex")]);
    }

    #[test]
    fn follows_moves() {
        let mut t = setup();
        t.m.add_tag(&t.e(&["Tex/a.png", "Tex/Sub/c.fbx", "Tex/Sub"]), "x").unwrap();
        t.m.set_favorite(&t.e(&["Tex/Sub", "Empty", "Tex/a.png"]), true).unwrap();
        t.mv("Tex/a.png", "Tex/Sub/z.png");
        t.sync();
        assert_eq!((t.tags("Tex/Sub/z.png"), t.tags("Tex/a.png").len()), (vec!["x"], 0));
        t.mv("Tex/Sub", "Moved");
        t.mv("Empty", "empty2");
        t.sync();
        assert_eq!(t.favs(), [("Moved", "Moved"), ("empty2", "empty2"), ("Moved/z.png", "z.png")]);
        assert_eq!((t.tags("Moved"), t.tags("Moved/c.fbx")), (vec!["x"], vec!["x"]));
        // Swapped names.
        t.m.add_tag(&t.e(&["Tex/b.png"]), "b").unwrap();
        t.mv("Tex/b.png", "Tex/t.png");
        t.sync();
        assert_eq!(t.tags("Tex/t.png"), ["b"]);
    }

    #[test]
    fn own_operations_are_followed_exactly() {
        let mut t = setup();
        let m = |a: &str, b: &str| Done::Moved(a.into(), b.into());
        let bin = |a: &str, b: &str| Done::Binned(a.into(), b.into());
        let back = |a: &str, b: &str| Done::Restored(a.into(), b.into());
        t.m.add_tag(&t.e(&["Tex/a.png"]), "a").unwrap();
        t.m.add_tag(&t.e(&["Tex/a.png", "Tex/b.png"]), "both").unwrap();
        t.m.add_tag(&t.e(&["Tex/b.png"]), "b").unwrap();
        t.m.set_favorite(&t.e(&["Tex/b.png"]), true).unwrap();
        // `a` replaces `b`, and all of it is taken back.
        t.m.apply(&[bin("Tex/b.png", "$R1"), m("Tex/a.png", "Tex/b.png")]).unwrap();
        assert_eq!((t.tags("Tex/a.png").len(), t.tags("Tex/b.png")), (0, vec!["a", "b", "both"]));
        t.m.apply(&[m("Tex/b.png", "Tex/a.png"), back("$R1", "Tex/b.png")]).unwrap();
        assert_eq!((t.tags("Tex/a.png"), t.tags("Tex/b.png")), (vec!["a", "both"], vec!["b", "both"]));
        assert_eq!(t.favs(), [("Tex/b.png", "b.png")]);
        // A folder, its neighbour with a similar name, and a change of case.
        t.m.add_tag(&t.e(&["Tex/Sub/c.fbx"]), "c").unwrap();
        t.m.apply(&[m("Tex", "tex"), m("Te", "X")]).unwrap();
        assert_eq!((t.tags("tex/Sub/c.fbx"), t.tags("tex/a.png")), (vec!["c"], vec!["a", "both"]));
        assert_eq!(t.favs(), [("tex/b.png", "b.png")]);
        // Deleted and brought back by Explorer.
        t.m.apply(&[bin("tex/a.png", "$R2")]).unwrap();
        assert_eq!(t.tags("tex/a.png"), ["a", "both"]);
    }

    #[test]
    fn identical_files_move_with_their_folder() {
        let mut t = setup();
        fs::write(t.p.abs("Tex/Sub/d.png"), "aaa").unwrap();
        let time = fs::metadata(t.p.abs("Tex/a.png")).unwrap().modified().unwrap();
        fs::File::options().write(true).open(t.p.abs("Tex/Sub/d.png")).unwrap().set_modified(time).unwrap();
        t.sync();
        t.m.add_tag(&t.e(&["Tex/Sub/d.png"]), "d").unwrap();
        t.mv("Tex", "New");
        t.sync();
        assert_eq!((t.tags("New/Sub/d.png"), t.tags("New/a.png").len()), (vec!["d"], 0));
        // Deleting a tagged file must not hand its tags to an identical copy.
        fs::remove_file(t.p.abs("New/Sub/d.png")).unwrap();
        t.sync();
        assert!(t.tags("New/a.png").is_empty());
    }

    #[test]
    fn found_again_later_or_with_a_lost_cache() {
        let mut t = setup();
        t.m.add_tag(&t.e(&["Tex/a.png", "Tex/b.png"]), "x").unwrap();
        // The disappearance and the new place are seen in separate rounds.
        let away = t._tmp.path().join("a.png");
        fs::rename(t.p.abs("Tex/a.png"), &away).unwrap();
        t.sync();
        assert_eq!(t.tags("Tex/a.png"), ["x"]);
        fs::rename(&away, t.p.abs("Empty/a2.png")).unwrap();
        t.sync();
        assert_eq!(t.tags("Empty/a2.png"), ["x"]);
        // Moved while the app was closed, and the cache was deleted.
        t.mv("Tex/b.png", "Empty/In/b.png");
        let other = Project { cache_dir: t._tmp.path().join("L2"), ..t.p.clone() };
        fs::create_dir_all(&other.cache_dir).unwrap();
        t.c = Catalog::open(&other).unwrap();
        t.sync();
        assert_eq!(t.tags("Empty/In/b.png"), ["x"]);
    }

    #[test]
    fn damaged_file_is_kept_and_restored() {
        let mut t = setup();
        t.m.add_tag(&t.e(&["Tex/a.png"]), "one").unwrap();
        t.m = Marks::load(&t.p).0;
        t.m.add_tag(&t.e(&["Tex/a.png"]), "two").unwrap();
        let f = t.p.pref_dir.join("marks.json");
        fs::write(&f, "{\"version\":1,\"items\":{\"Te").unwrap();
        let (m, note) = Marks::load(&t.p);
        assert!(note.is_some());
        assert_eq!(m.tags("Tex/a.png").collect::<Vec<_>>(), ["one"]);
        t.m = m;
        t.m.add_tag(&t.e(&["Tex/b.png"]), "three").unwrap();
        assert_eq!(Marks::load(&t.p).0.all_tags().len(), 2);
        assert!(fs::read_dir(&t.p.pref_dir).unwrap().flatten().any(|e| e.file_name().to_string_lossy().starts_with("marks.broken-")));
        // Written by a later version: look, but do not touch.
        fs::write(&f, "{\"version\":2}").unwrap();
        let (mut m, note) = Marks::load(&t.p);
        assert!(note.is_some() && m.add_tag(&t.e(&["Tex/b.png"]), "x").is_err());
        assert_eq!(fs::read_to_string(&f).unwrap(), "{\"version\":2}");
    }

    #[test]
    fn two_windows_do_not_overwrite_each_other() {
        let mut t = setup();
        let mut other = Marks::load(&t.p).0;
        t.m.add_tag(&t.e(&["Tex/a.png"]), "one").unwrap();
        other.add_tag(&t.e(&["Tex/b.png"]), "two").unwrap();
        t.m = Marks::load(&t.p).0;
        assert_eq!((t.tags("Tex/a.png"), t.tags("Tex/b.png")), (vec!["one"], vec!["two"]));
    }

    #[test]
    fn tags_are_renamed_merged_and_taken_back() {
        let mut t = setup();
        let e = |r: &str| Entry { rel: r.into(), kind: Kind::Other, size: 1, mtime: 1, key: 0, thumb: crate::ThumbState::None, meta: Default::default(), added: 1, online: false };
        t.m.add_tag(&[e("a"), e("b")], "rock").unwrap();
        t.m.add_tag(&[e("b"), e("c")], "岩").unwrap();
        let tags = |m: &Marks| ["a", "b", "c"].map(|r| m.tags(r).collect::<Vec<_>>().join("+"));
        let before = tags(&t.m);
        assert_eq!(t.m.rename_tag("rock", "  ").unwrap(), None);
        assert_eq!(t.m.rename_tag("rock", "rock").unwrap(), None);
        assert_eq!(t.m.rename_tag("none", "x").unwrap(), None);
        // Only the spelling.
        let r = t.m.rename_tag("rock", "Rock").unwrap().unwrap();
        assert_eq!((r.files(), tags(&t.m)), (2, ["Rock".into(), "Rock+岩".into(), "岩".into()]));
        assert_eq!(t.m.undo_rename_tag(&r).unwrap(), 0);
        assert_eq!(tags(&t.m), before);
        // Into one that exists: what had both keeps both when it is taken back.
        let r = t.m.rename_tag("rock", " 岩 ").unwrap().unwrap();
        assert_eq!(tags(&t.m), ["岩", "岩", "岩"]);
        assert_eq!(t.m.all_tags().len(), 1);
        let (mut again, _) = Marks::load(&t.p);
        assert_eq!(tags(&again), ["岩", "岩", "岩"]);
        again.remove_tag(&[e("a")], "岩").unwrap();
        assert_eq!(again.undo_rename_tag(&r).unwrap(), 1);
        assert_eq!(tags(&again), ["", "rock+岩", "岩"]);
    }

    #[test]
    fn favourites_are_ordered_and_repointed() {
        let mut t = setup();
        let e = |r: &str| Entry { rel: r.into(), kind: Kind::Dir, size: 0, mtime: 1, key: 0, thumb: crate::ThumbState::None, meta: Default::default(), added: 1, online: false };
        t.m.set_favorite(&[e("a"), e("b"), e("c")], true).unwrap();
        let order = |m: &Marks| m.favorites().iter().map(|f| f.path.clone()).collect::<Vec<_>>().concat();
        for (path, to, want) in [("a", 2, "bac"), ("a", 9, "bca"), ("a", 0, "abc"), ("b", 1, "abc"), ("b", 2, "abc"), ("c", 1, "acb"), ("x", 0, "acb")] {
            t.m.move_favorite(path, to).unwrap();
            assert_eq!(order(&t.m), want, "{path} {to}");
        }
        t.m.rename_favorite("c", "名").unwrap();
        assert!(t.m.repoint_favorite("c", &e("b")).is_err());
        assert!(t.m.repoint_favorite("c", &e("d/n")).unwrap());
        assert_eq!((order(&t.m).as_str(), t.m.favorites()[1].label()), ("ad/nb", "名"));
    }

    #[test]
    fn favourites_out_of_the_project() {
        let mut t = setup();
        let far = |rel: &str| Entry { rel: rel.into(), ..t.e(&["Tex/a.png"]).remove(0) };
        let (a, b) = (far("D:/Lib/a.png"), Entry { kind: Kind::Dir, ..far("D:/Lib/S") });
        t.m.set_favorite(&[a, b], true).unwrap();
        t.m.set_favorite(&t.e(&["Tex/b.png"]), true).unwrap();
        let on = |m: &Marks| m.favorites().iter().map(|f| (f.path.clone(), f.is_file())).collect::<Vec<_>>();
        let all = [("D:/Lib/a.png".to_string(), true), ("D:/Lib/S".into(), false), ("Tex/b.png".into(), true)];
        assert_eq!(on(&t.m), all);
        // A copy in the project has its size and time. Earlier versions go by the print alone, so there is none.
        let text = fs::read_to_string(t.p.pref_dir.join("marks.json")).unwrap();
        assert_eq!(text.matches("print").count(), 1);
        let (fresh, cat) = (t.e(&["Tex/a.png"]), t.c.entries().clone());
        t.m.follow(&Trail::new(&[], &fresh, &cat)).unwrap();
        assert_eq!(on(&Marks::load(&t.p).0), all);
        // Along with what the app does itself, over the border too; tags stay on this side.
        t.m.add_tag(&t.e(&["Tex/b.png"]), "x").unwrap();
        let go = |m: &mut Marks, a: &str, b: &str| m.apply(&[Done::Moved(a.into(), b.into())]).unwrap();
        go(&mut t.m, "D:/Lib", "D:/New");
        go(&mut t.m, "Tex/b.png", "D:/New/b.png");
        assert_eq!(on(&t.m), [("D:/New/a.png".to_string(), true), ("D:/New/S".into(), false), ("D:/New/b.png".into(), true)]);
        assert!(t.m.has_tag("Tex/b.png", "x") && !t.m.has_tag("D:/New/b.png", "x"));
        go(&mut t.m, "D:/New/b.png", "Tex/b.png");
        assert_eq!(on(&t.m)[2], all[2]);
    }
}
