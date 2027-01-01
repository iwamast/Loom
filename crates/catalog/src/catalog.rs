use crate::{Project, fnv1a};
use anyhow::{Context, Result};
use rusqlite::{Connection, params};
use serde::{Deserialize, Serialize};
use std::collections::{BTreeMap, BTreeSet, HashMap};
use std::ops::Bound;
use std::path::{Path, PathBuf};
use std::time::UNIX_EPOCH;

const SCHEMA: i32 = 2;
/// Files whose content is only fetched when it is read.
pub const ONLINE: u32 = 0x1000 | 0x4_0000 | 0x40_0000;
const HIDDEN: u32 = 0x2;
const DIRECTORY: u32 = 0x10;
const SYSTEM: u32 = 0x4;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Kind {
    Dir = 0,
    Image = 1,
    Mesh = 2,
    Other = 3,
}

impl Kind {
    pub fn of(name: &str) -> Self {
        match ext(name).as_str() {
            "jpg" | "jpeg" | "png" | "tga" | "tif" | "tiff" | "exr" | "hdr" | "gif" => Self::Image,
            "fbx" | "obj" | "bgeo" | "bgeo.sc" | "geo" => Self::Mesh,
            _ => Self::Other,
        }
    }
}

/// Files of Photoshop, Illustrator and PureRef: there is a picture of them, though they are no textures.
fn is_drawing(name: &str) -> bool {
    matches!(ext(name).as_str(), "psd" | "psb" | "ai" | "pur")
}

fn is_scene(name: &str) -> bool {
    matches!(ext(name).as_str(), "ma" | "mb")
}

/// Whether the worker makes a picture of it. `saved`: of a scene, as in `Meta`.
fn drawn(kind: Kind, name: &str, saved: i64) -> bool {
    matches!(kind, Kind::Image | Kind::Mesh) || kind == Kind::Other && (is_drawing(name) || is_scene(name) && saved != 0)
}

/// Where Maya keeps pictures of scenes, beside them: `a.ma.swatch` is that of `a.ma`.
const SWATCHES: [&str; 2] = [".mayaSwatches", "mayaSwatches"];
const SWATCH: &str = ".swatch";

/// The scene that a picture belongs to.
fn scene_of(rel: &str) -> Option<String> {
    let (dir, name) = rel.rsplit_once('/')?;
    let scene = name.get(..name.len().checked_sub(SWATCH.len())?).filter(|n| name[n.len()..].eq_ignore_ascii_case(SWATCH) && is_scene(n))?;
    let (place, own) = dir.rsplit_once('/').map_or(("", dir), |d| d);
    SWATCHES.iter().any(|s| own.eq_ignore_ascii_case(s)).then(|| if place.is_empty() { scene.into() } else { format!("{place}/{scene}") })
}

/// When the pictures of the scenes in a folder were saved, by the names of the scenes in small letters.
fn swatches(dir: &Path) -> HashMap<String, i64> {
    let mut all = HashMap::new();
    for e in SWATCHES.iter().filter_map(|s| std::fs::read_dir(dir.join(s)).ok()).flatten().flatten() {
        let name = e.file_name().to_string_lossy().to_lowercase();
        if let (Some(n), Ok(m)) = (name.strip_suffix(SWATCH).filter(|n| is_scene(n)), e.metadata()) {
            all.entry(n.to_string()).or_insert(time(m.modified()).max(1));
        }
    }
    all
}

fn ext(name: &str) -> String {
    // Houdini's compressed geometry has a two-part extension.
    if name.to_ascii_lowercase().ends_with(".bgeo.sc") {
        return "bgeo.sc".into();
    }
    name.rsplit_once('.').map(|(_, e)| e.to_ascii_lowercase()).unwrap_or_default()
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ThumbState {
    /// Not a type we render; show an icon.
    None = 0,
    Pending = 1,
    Ready = 2,
    Failed = 3,
}

/// Facts learnt while making the thumbnail.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Meta {
    /// When the picture was saved that Maya keeps beside a scene, in the units of `mtime`; 0 if there is none.
    pub saved: i64,
    pub width: Option<u32>,
    pub height: Option<u32>,
    pub channels: Option<u8>,
    pub bits: Option<u8>,
    pub float: bool,
    /// Whether the alpha channel was taken for what can be seen.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub cut: Option<bool>,
    pub triangles: Option<u64>,
    pub vertices: Option<u64>,
    pub parts: Option<u32>,
    pub error: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub dress: Option<Box<Dress>>,
}

/// What a model has on in its picture.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Dress {
    pub materials: Vec<String>,
    /// Another number would mean another picture.
    pub sign: u64,
    /// Names of the pictures that the file asks for, and of those that cut holes, in small letters.
    pub pictures: Vec<String>,
    /// The pictures on it that are in the project. None if it was drawn before that was asked.
    pub bases: Option<Vec<String>>,
    /// As `sign`, for what cuts holes into those.
    pub cuts: u64,
}

#[derive(Clone, Debug, PartialEq)]
pub struct Entry {
    /// Path below the root with `/` separators, e.g. `Mesh/Env/a.fbx`.
    pub rel: String,
    pub kind: Kind,
    pub size: u64,
    /// 100 ns units since the Unix epoch (Windows file time resolution).
    pub mtime: i64,
    pub key: u64,
    pub thumb: ThumbState,
    pub meta: Meta,
    /// When it came into the project, in the units of `mtime`; 0 if that is not known.
    pub added: i64,
    /// Reading it would download it. Only told for files outside of the project.
    pub online: bool,
}

impl Entry {
    fn new(f: Found) -> Self {
        let (size, mtime, saved) = (f.size.to_le_bytes(), f.mtime.to_le_bytes(), f.saved.to_le_bytes());
        let all: [&[u8]; 4] = [f.rel.as_bytes(), &size, &mtime, &saved];
        let key = fnv1a(if f.saved == 0 { &all[..3] } else { &all });
        let thumb = if drawn(f.kind, &f.rel, f.saved) { ThumbState::Pending } else { ThumbState::None };
        Self { rel: f.rel, kind: f.kind, size: f.size, mtime: f.mtime, key, thumb, meta: Meta { saved: f.saved, ..Meta::default() }, added: 0, online: false }
    }
    pub fn name(&self) -> &str {
        self.rel.rsplit('/').next().unwrap()
    }
    pub fn parent(&self) -> &str {
        parent(&self.rel)
    }
    /// It can be looked at as a picture, also if it is no texture.
    pub fn is_picture(&self) -> bool {
        self.kind == Kind::Image || self.kind == Kind::Other && (is_drawing(self.name()) || is_scene(self.name()) && self.thumb != ThumbState::None)
    }
    pub fn ext(&self) -> String {
        if self.kind == Kind::Dir { String::new() } else { ext(self.name()) }
    }
}

fn parent(rel: &str) -> &str {
    rel.rsplit_once('/').map_or("", |(d, _)| d)
}

#[derive(Clone, Debug)]
struct Found {
    rel: String,
    kind: Kind,
    size: u64,
    mtime: i64,
    created: i64,
    online: bool,
    saved: i64,
}

fn time(t: std::io::Result<std::time::SystemTime>) -> i64 {
    t.ok().and_then(|t| t.duration_since(UNIX_EPOCH).ok()).map_or(0, |d| (d.as_nanos() / 100) as i64)
}

/// Whether nothing would be left.
pub fn hides_all(pattern: &str) -> bool {
    pattern.contains('*') && pattern.chars().all(|c| "*?./\\ ".contains(c))
}

/// `*` stands for anything within a name, `?` for one letter. Neither can be in a name on Windows.
fn fits(pattern: &str, name: &str) -> bool {
    if !pattern.contains(['*', '?']) {
        return pattern == name;
    }
    let (p, n): (Vec<char>, Vec<char>) = (pattern.chars().collect(), name.chars().collect());
    // Where to go on when the last `*` has to stand for one letter more.
    let (mut i, mut j, mut again) = (0, 0, None);
    while j < n.len() {
        if p.get(i) == Some(&'*') {
            again = Some((i, j));
            i += 1;
        } else if p.get(i).is_some_and(|c| *c == '?' || *c == n[j]) {
            (i, j) = (i + 1, j + 1);
        } else if let Some((a, b)) = again {
            again = Some((a, b + 1));
            (i, j) = (a + 1, b + 1);
        } else {
            return false;
        }
    }
    p[i..].iter().all(|c| *c == '*')
}

/// `**` stands for any number of folders, also none.
fn fits_path(pattern: &str, rel: &str) -> bool {
    fn go(p: &[&str], r: &[&str]) -> bool {
        match (p.first(), r.first()) {
            (Some(&"**"), _) => go(&p[1..], r) || !r.is_empty() && go(p, &r[1..]),
            (Some(a), Some(b)) => fits(a, b) && go(&p[1..], &r[1..]),
            (a, b) => a.is_none() && b.is_none(),
        }
    }
    if pattern.contains(['*', '?']) { go(&pattern.split('/').collect::<Vec<_>>(), &rel.split('/').collect::<Vec<_>>()) } else { pattern == rel }
}

/// What is left out: hidden files as in the Explorer, and what the user names. All in lower case.
#[derive(Default)]
struct Skip {
    /// Hidden files are wanted. Those that belong to Windows as well stay out, as in the Explorer.
    hidden: bool,
    names: Vec<String>,
    /// From the root, for those that were given with a `/`.
    paths: Vec<String>,
    list: crate::ignore::List,
}

impl Skip {
    fn new(p: &Project) -> Self {
        let mut s = Self { hidden: p.hidden, list: crate::ignore::List::new(p.exclude_file.as_ref().map(|f| p.abs(f)).as_deref(), &p.root), ..Self::default() };
        for x in p.shared.ignore.iter().chain(&p.exclude) {
            let x = x.trim().replace('\\', "/").to_lowercase();
            let path = x.trim_matches('/');
            if path.is_empty() || hides_all(path) {
                continue;
            }
            if x.contains('/') { s.paths.push(path.into()) } else { s.names.push(x) }
        }
        s
    }

    fn hits(&self, rel: &str, dir: impl Fn() -> bool) -> bool {
        let rel = rel.to_lowercase();
        let n = rel.rsplit('/').next().unwrap();
        // Our own, half written: files being unpacked (crates/files/src/archive.rs) and the shared settings.
        n.starts_with(".loom-tmp-") || n.starts_with("loom.project.json.") || n.starts_with("cliotheca.project.json.") || self.names.iter().any(|x| fits(x, n)) || self.paths.iter().any(|x| fits_path(x, &rel)) || self.list.hits(&rel, dir)
    }

    fn unseen(&self, attributes: u32) -> bool {
        attributes & HIDDEN != 0 && (!self.hidden || attributes & SYSTEM != 0)
    }
}

/// What is directly in the folder at `dir`, whose path in the catalog is `rel`.
fn scan(dir: &Path, rel: &str, skip: &Skip) -> std::io::Result<Vec<Found>> {
    use std::os::windows::fs::MetadataExt;
    let mut out = vec![];
    for e in std::fs::read_dir(dir)?.flatten() {
        let name = e.file_name().to_string_lossy().into_owned();
        // On Windows this metadata comes with the listing: no extra disk access.
        let Ok(m) = e.metadata() else { continue };
        // Links and junctions are skipped: they can loop back into the project.
        let rel = if rel.is_empty() { name.clone() } else { format!("{rel}/{name}") };
        if m.is_symlink() || skip.unseen(m.file_attributes()) || skip.hits(&rel, || m.is_dir()) {
            continue;
        }
        out.push(if m.is_dir() {
            Found { rel, kind: Kind::Dir, size: 0, mtime: 0, created: 0, online: false, saved: 0 }
        } else {
            Found { rel, kind: Kind::of(&name), size: m.len(), mtime: time(m.modified()), created: time(m.created()), online: m.file_attributes() & ONLINE != 0, saved: 0 }
        });
    }
    let scene = |f: &Found| f.kind == Kind::Other && is_scene(&f.rel);
    if out.iter().any(scene) {
        let all = swatches(dir);
        for f in out.iter_mut().filter(|f| scene(f)) {
            f.saved = all.get(&f.rel.rsplit('/').next().unwrap().to_lowercase()).copied().unwrap_or(0);
        }
    }
    Ok(out)
}

/// A folder outside of the project. Nothing is opened, so nothing is downloaded.
/// `online`: the drive does not tell which files are only online, so any may be.
/// `hidden`: with the hidden files.
pub fn look(dir: &Path, rel: &str, online: bool, hidden: bool) -> std::io::Result<Vec<Entry>> {
    let found = scan(dir, rel, &Skip { hidden, ..Skip::default() })?;
    Ok(found.into_iter().map(|f| told(f, online)).collect())
}

fn told(f: Found, online: bool) -> Entry {
    let on = (f.online || online) && f.kind != Kind::Dir;
    let mut e = Entry::new(f);
    if on {
        (e.online, e.thumb) = (true, ThumbState::None);
    }
    e
}

/// One thing outside of the project, from what its folder tells about it. Equal to what `look` finds there.
/// `times`: changed and made, in steps of 100 ns since 1970.
pub fn entry_at(rel: &str, attributes: u32, size: u64, times: (i64, i64), online: bool) -> Entry {
    let dir = attributes & DIRECTORY != 0;
    let kind = if dir { Kind::Dir } else { Kind::of(rel.rsplit('/').next().unwrap()) };
    let (size, times) = if dir { (0, (0, 0)) } else { (size, times) };
    let name = rel.rsplit('/').next().unwrap();
    let saved = if !dir && is_scene(name) { Path::new(rel).parent().and_then(|d| swatches(d).remove(&name.to_lowercase())).unwrap_or(0) } else { 0 };
    told(Found { rel: rel.into(), kind, size, mtime: times.0, created: times.1, online: !dir && attributes & ONLINE != 0, saved }, online)
}

/// Folders carry no identity of their own: judge by where their files went.
fn moved_dirs(files: &[(String, String)], gone: &[&Entry], fresh: &[Entry]) -> Vec<(String, String)> {
    let old: BTreeSet<&str> = gone.iter().filter(|e| e.kind == Kind::Dir).map(|e| e.rel.as_str()).collect();
    let new: BTreeSet<&str> = fresh.iter().filter(|e| e.kind == Kind::Dir).map(|e| e.rel.as_str()).collect();
    let mut votes: BTreeMap<&str, BTreeMap<&str, usize>> = BTreeMap::new();
    for (a, b) in files {
        let (mut a, mut b) = (a.as_str(), b.as_str());
        while let (Some((da, na)), Some((db, nb))) = (a.rsplit_once('/'), b.rsplit_once('/')) {
            if na != nb {
                break;
            }
            if old.contains(da) && new.contains(db) {
                *votes.entry(da).or_default().entry(db).or_default() += 1;
            }
            (a, b) = (da, db);
        }
    }
    let mut out: BTreeMap<&str, &str> = BTreeMap::new();
    for (a, v) in &votes {
        out.insert(a, v.iter().max_by_key(|x| x.1).unwrap().0);
    }
    // Folders without files: only when there is a single, equally built candidate.
    let top = |s: &BTreeSet<&str>, taken: &dyn Fn(&str) -> bool| -> Vec<String> {
        s.iter().filter(|r| !s.contains(parent(r)) && !taken(r)).map(|r| r.to_string()).collect()
    };
    let a = top(&old, &|r| out.contains_key(r));
    let b = top(&new, &|r| out.values().any(|v| *v == r));
    let mut out: Vec<_> = out.into_iter().map(|(a, b)| (a.to_string(), b.to_string())).collect();
    if let ([a], [b]) = (a.as_slice(), b.as_slice()) {
        let inside = |s: &BTreeSet<&str>, d: &str| -> Vec<String> {
            s.iter().filter_map(|r| r.strip_prefix(d)).filter(|t| t.is_empty() || t.starts_with('/')).map(str::to_string).collect()
        };
        let empty = |mut it: Box<dyn Iterator<Item = &Entry> + '_>, d: &str| {
            !it.any(|e| e.kind != Kind::Dir && e.rel.strip_prefix(d).is_some_and(|t| t.starts_with('/')))
        };
        let name = |r: &str| r.rsplit('/').next().unwrap().to_string();
        let shape = inside(&old, a);
        if (parent(a) == parent(b) || name(a) == name(b))
            && shape == inside(&new, b)
            && empty(Box::new(gone.iter().copied()), a)
            && empty(Box::new(fresh.iter()), b)
        {
            out.extend(shape.iter().map(|t| (format!("{a}{t}"), format!("{b}{t}"))));
        }
    }
    out
}

#[derive(Default, Debug)]
pub struct Delta {
    pub upserted: Vec<Entry>,
    pub removed: Vec<String>,
    /// Old and new place of files and folders among the above that are the same thing, moved.
    pub moved: Vec<(String, String)>,
}

impl Delta {
    pub fn is_empty(&self) -> bool {
        self.upserted.is_empty() && self.removed.is_empty()
    }
}

pub struct Catalog {
    root: PathBuf,
    skip: Skip,
    db: Connection,
    entries: BTreeMap<String, Entry>,
}

fn open_db(path: &Path) -> Result<Connection> {
    let db = Connection::open(path)?;
    db.busy_timeout(std::time::Duration::from_secs(5))?;
    db.execute_batch("PRAGMA journal_mode=WAL; PRAGMA synchronous=NORMAL;")?;
    let v: i32 = db.query_row("PRAGMA user_version", [], |r| r.get(0))?;
    if v == 1 {
        db.execute_batch(&format!("ALTER TABLE entry ADD COLUMN added INTEGER NOT NULL DEFAULT 0; PRAGMA user_version={SCHEMA};"))?;
    } else if v != SCHEMA {
        // Only a cache: rebuild instead of migrating.
        db.execute_batch(&format!(
            "DROP TABLE IF EXISTS entry;
             CREATE TABLE entry(rel TEXT PRIMARY KEY, kind INTEGER NOT NULL, size INTEGER NOT NULL,
               mtime INTEGER NOT NULL, key INTEGER NOT NULL, thumb INTEGER NOT NULL, meta TEXT NOT NULL, added INTEGER NOT NULL) WITHOUT ROWID;
             PRAGMA user_version={SCHEMA};"
        ))?;
    }
    Ok(db)
}

fn load(db: &Connection) -> Result<BTreeMap<String, Entry>> {
    let mut st = db.prepare("SELECT rel,kind,size,mtime,key,thumb,meta,added FROM entry")?;
    let rows = st.query_map([], |r| {
        Ok(Entry {
            rel: r.get(0)?,
            kind: match r.get::<_, i64>(1)? {
                0 => Kind::Dir,
                1 => Kind::Image,
                2 => Kind::Mesh,
                _ => Kind::Other,
            },
            size: r.get::<_, i64>(2)? as u64,
            mtime: r.get(3)?,
            key: r.get::<_, i64>(4)? as u64,
            thumb: match r.get::<_, i64>(5)? {
                1 => ThumbState::Pending,
                2 => ThumbState::Ready,
                3 => ThumbState::Failed,
                _ => ThumbState::None,
            },
            meta: serde_json::from_str(&r.get::<_, String>(6)?).unwrap_or_default(),
            added: r.get(7)?,
            online: false,
        })
    })?;
    // An older version may not have known what is in it.
    let learn = |mut e: Entry| {
        if e.kind != Kind::Dir {
            e.kind = Kind::of(e.name());
        }
        if e.thumb == ThumbState::None && drawn(e.kind, e.name(), e.meta.saved) {
            e.thumb = ThumbState::Pending;
        }
        (e.rel.clone(), e)
    };
    Ok(rows.map(|r| r.map(learn)).collect::<rusqlite::Result<_>>()?)
}

impl Catalog {
    /// Opens the cache and returns immediately with what was known last time.
    pub fn open(p: &Project) -> Result<Self> {
        let file = p.cache_dir.join("catalog.db");
        let (db, entries) = match open_db(&file).and_then(|db| load(&db).map(|e| (db, e))) {
            Ok(x) => x,
            Err(_) => {
                // Damaged cache: start over.
                for s in ["", "-wal", "-shm"] {
                    let _ = std::fs::remove_file(p.cache_dir.join(format!("catalog.db{s}")));
                }
                (open_db(&file).with_context(|| file.display().to_string())?, BTreeMap::new())
            }
        };
        Ok(Self { root: p.root.clone(), skip: Skip::new(p), db, entries })
    }

    pub fn entries(&self) -> &BTreeMap<String, Entry> {
        &self.entries
    }

    /// After the names to leave out changed. The next full walk tells what that means.
    pub fn set_skip(&mut self, p: &Project) {
        self.skip = Skip::new(p);
    }

    /// The text file with what is left out was changed.
    pub fn skip_changed(&self) -> bool {
        self.skip.list.stale()
    }

    /// Reads everything anew. Files that are the same keep their picture and the day they came.
    pub fn rebuild(&mut self) -> Result<Delta> {
        let old = std::mem::take(&mut self.entries);
        self.db.execute("DELETE FROM entry", [])?;
        let mut d = match self.sync_all() {
            Ok(d) => d,
            Err(e) => {
                // The folder cannot be read now: what was known is still the best there is.
                self.entries = old;
                let all: Vec<_> = self.entries.values().cloned().collect();
                self.write_all(&all)?;
                return Err(e);
            }
        };
        for e in &mut d.upserted {
            match old.get(&e.rel) {
                Some(o) if (o.kind, o.size, o.mtime, o.meta.saved) == (e.kind, e.size, e.mtime, e.meta.saved) => *e = o.clone(),
                Some(o) => e.added = o.added,
                None => e.added = time(Ok(std::time::SystemTime::now())),
            }
        }
        self.write_all(&d.upserted)?;
        d.removed = old.into_keys().filter(|r| !self.entries.contains_key(r)).collect();
        Ok(d)
    }

    /// All pictures are to be made again.
    /// Those that `f` is true for are to be made again.
    pub fn forget_thumbs(&mut self, f: impl Fn(&Entry) -> bool) -> Result<Vec<Entry>> {
        let all: Vec<_> = self.entries.values().filter(|e| f(e) && !matches!(e.thumb, ThumbState::None | ThumbState::Pending)).map(|e| Entry { thumb: ThumbState::Pending, ..e.clone() }).collect();
        self.write_all(&all)?;
        Ok(all)
    }

    fn write_all(&mut self, all: &[Entry]) -> Result<()> {
        let tx = self.db.transaction()?;
        for e in all {
            write(&tx, e)?;
        }
        tx.commit()?;
        for e in all {
            self.entries.insert(e.rel.clone(), e.clone());
        }
        Ok(())
    }

    fn abs(&self, rel: &str) -> PathBuf {
        if rel.is_empty() { self.root.clone() } else { self.root.join(rel) }
    }

    /// Lists one folder. With `deep`, continues into every sub-folder.
    /// Sub-folders that cannot be read are reported so their entries are kept, not deleted.
    fn list(&self, dir: &str, deep: bool, unreadable: &mut Vec<String>) -> std::io::Result<Vec<Found>> {
        let mut out = vec![];
        let mut stack = vec![dir.to_string()];
        while let Some(d) = stack.pop() {
            match scan(&self.abs(&d), &d, &self.skip) {
                Ok(v) => {
                    if deep {
                        stack.extend(v.iter().filter(|f| f.kind == Kind::Dir).map(|f| f.rel.clone()));
                    }
                    out.extend(v);
                }
                Err(e) if d == dir => return Err(e),
                Err(_) => unreadable.push(d),
            }
        }
        Ok(out)
    }

    /// Everything strictly below `dir`.
    fn below<'a>(&'a self, dir: &str) -> impl Iterator<Item = &'a Entry> + use<'a> {
        let (from, prefix) = if dir.is_empty() {
            (Bound::Unbounded, String::new())
        } else {
            let p = format!("{dir}/");
            (Bound::Included(p.clone()), p)
        };
        self.entries.range::<String, _>((from, Bound::Unbounded)).map(|(_, e)| e).take_while(move |e| e.rel.starts_with(&prefix))
    }

    /// Full walk of the project.
    pub fn sync_all(&mut self) -> Result<Delta> {
        let mut unreadable = vec![];
        let found = self.list("", true, &mut unreadable).with_context(|| self.root.display().to_string())?;
        let seen: std::collections::HashSet<&str> = found.iter().map(|f| f.rel.as_str()).collect();
        let gone = self
            .entries
            .keys()
            .filter(|r| !seen.contains(r.as_str()))
            .filter(|r| !unreadable.iter().any(|u| r.strip_prefix(u.as_str()).is_some_and(|t| t.starts_with('/'))))
            .cloned()
            .collect();
        self.apply(found, gone)
    }

    /// Re-reads only the folders that contain the changed paths. Listing the folder, rather
    /// than testing each path, gives the true letter case and copes with events that arrive late.
    pub fn sync_paths(&mut self, paths: &[PathBuf]) -> Result<Delta> {
        let mut dirs = BTreeSet::new();
        for p in paths {
            let Ok(rel) = p.strip_prefix(&self.root) else { continue };
            let rel = rel.to_string_lossy().replace('\\', "/");
            // The picture of a scene tells about the scene, also if it is left out itself.
            let scene = scene_of(&rel).map(|s| (self.abs(&s), s));
            for (p, rel) in scene.iter().map(|s| (&s.0, &s.1)).chain([(p, &rel)]) {
                if rel.match_indices('/').map(|(i, _)| i).chain([rel.len()]).any(|i| self.skip.hits(&rel[..i], || i < rel.len() || p.is_dir())) {
                    continue;
                }
                dirs.insert(parent(rel).to_string());
            }
        }
        let mut found: BTreeMap<String, Found> = BTreeMap::new();
        let mut gone: BTreeSet<String> = BTreeSet::new();
        let mut done = BTreeSet::new();
        // Parents sort before their children, so a renamed folder is seen before its old contents.
        for mut d in dirs {
            let (d, children) = loop {
                let known = d.is_empty()
                    || (!gone.contains(&d) && self.entries.get(&d).is_some_and(|e| e.kind == Kind::Dir));
                if known {
                    match self.list(&d, false, &mut vec![]) {
                        Ok(c) => break (d, c),
                        Err(e) if d.is_empty() => return Err(e).context(self.root.display().to_string()),
                        Err(_) => {}
                    }
                }
                d = parent(&d).to_string();
            };
            if !done.insert(d.clone()) {
                continue;
            }
            let names: std::collections::HashSet<&str> = children.iter().map(|c| c.rel.as_str()).collect();
            let depth = if d.is_empty() { 0 } else { d.len() + 1 };
            for e in self.below(&d) {
                let direct = match e.rel[depth..].find('/') {
                    Some(i) => &e.rel[..depth + i],
                    None => &e.rel,
                };
                if !names.contains(direct) {
                    gone.insert(e.rel.clone());
                }
            }
            for c in children {
                if c.kind == Kind::Dir && !self.entries.contains_key(&c.rel) {
                    let sub = self.list(&c.rel, true, &mut vec![]).unwrap_or_default();
                    found.extend(sub.into_iter().map(|f| (f.rel.clone(), f)));
                }
                found.insert(c.rel.clone(), c);
            }
        }
        self.apply(found.into_values().collect(), gone.into_iter().collect())
    }

    fn apply(&mut self, found: Vec<Found>, gone: Vec<String>) -> Result<Delta> {
        // A vanished and a new file with equal type, size and time are one moved file:
        // keep its thumbnail. Ambiguous matches are simply rendered again.
        let mut moved: HashMap<(String, u64, i64), Vec<&str>> = HashMap::new();
        for g in &gone {
            if let Some(e) = self.entries.get(g).filter(|e| e.kind != Kind::Dir) {
                moved.entry((e.ext(), e.size, e.mtime)).or_default().push(g);
            }
        }
        let now = time(Ok(std::time::SystemTime::now()));
        // On the first look nothing is known to be new, except by when the files were made.
        let first = self.entries.is_empty();
        let (mut fresh, mut dated) = (vec![], vec![]);
        for f in found {
            let made = if f.created == 0 { f.mtime } else { f.created }.clamp(1, now);
            let old = self.entries.get(&f.rel);
            if let Some(e) = old.filter(|e| (e.kind, e.size, e.mtime, e.meta.saved) == (f.kind, f.size, f.mtime, f.saved)) {
                // Seen by an older version, which did not write this down.
                if e.added == 0 {
                    dated.push(Entry { added: made, ..e.clone() });
                }
                continue;
            }
            let added = match old {
                Some(e) if e.added != 0 => e.added,
                None if !first => now,
                _ => made,
            };
            fresh.push(Entry { added, ..Entry::new(f) });
        }
        let mut wanted: HashMap<(String, u64, i64), Vec<usize>> = HashMap::new();
        for (i, e) in fresh.iter().enumerate().filter(|(_, e)| e.kind != Kind::Dir) {
            wanted.entry((e.ext(), e.size, e.mtime)).or_default().push(i);
        }
        let mut pairs = vec![];
        for (k, new) in &wanted {
            let Some(old) = moved.get(k) else { continue };
            if let ([o], [n]) = (old.as_slice(), new.as_slice()) {
                pairs.push((o.to_string(), *n));
                continue;
            }
            // Identical files: the name tells them apart, if it is unique as well.
            for o in old {
                let name = |r: &str| r.rsplit('/').next().unwrap().to_string();
                let same: Vec<_> = new.iter().filter(|i| fresh[**i].name() == name(o)).collect();
                if let ([n], 1) = (same.as_slice(), old.iter().filter(|x| name(x) == name(o)).count()) {
                    pairs.push((o.to_string(), **n));
                }
            }
        }
        let mut moved = vec![];
        for (o, n) in pairs {
            let (old, e) = (&self.entries[&o], &mut fresh[n]);
            e.added = old.added;
            // A scene may have left its picture behind.
            if e.meta.saved == old.meta.saved {
                (e.key, e.thumb, e.meta) = (old.key, old.thumb, old.meta.clone());
            }
            moved.push((o, e.rel.clone()));
        }
        let old: Vec<&Entry> = gone.iter().filter_map(|g| self.entries.get(g)).collect();
        moved.extend(moved_dirs(&moved, &old, &fresh));
        fresh.append(&mut dated);
        let delta = Delta { upserted: fresh, removed: gone, moved };
        if !delta.is_empty() {
            let tx = self.db.transaction()?;
            {
                let mut del = tx.prepare_cached("DELETE FROM entry WHERE rel=?1")?;
                for r in &delta.removed {
                    del.execute([r])?;
                }
                for e in &delta.upserted {
                    write(&tx, e)?;
                }
            }
            tx.commit()?;
            for r in &delta.removed {
                self.entries.remove(r);
            }
            for e in &delta.upserted {
                self.entries.insert(e.rel.clone(), e.clone());
            }
        }
        Ok(delta)
    }

    /// Records a thumbnail result; `None` if the file changed or vanished in the meantime.
    pub fn set_thumb(&mut self, rel: &str, key: u64, state: ThumbState, meta: Option<Meta>) -> Result<Option<Entry>> {
        let Some(e) = self.entries.get_mut(rel).filter(|e| e.key == key) else { return Ok(None) };
        e.thumb = state;
        if let Some(m) = meta {
            e.meta = Meta { saved: e.meta.saved, ..m };
        }
        write(&self.db, e)?;
        Ok(Some(e.clone()))
    }
}

fn write(db: &Connection, e: &Entry) -> Result<()> {
    db.prepare_cached("INSERT OR REPLACE INTO entry VALUES(?1,?2,?3,?4,?5,?6,?7,?8)")?.execute(params![
        e.rel,
        e.kind as i64,
        e.size as i64,
        e.mtime,
        e.key as i64,
        e.thumb as i64,
        serde_json::to_string(&e.meta)?,
        e.added
    ])?;
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::fs;

    struct T {
        _tmp: tempfile::TempDir,
        p: Project,
        c: Catalog,
    }

    fn setup() -> T {
        let tmp = tempfile::tempdir().unwrap();
        let root = tmp.path().join("Proj");
        fs::create_dir_all(root.join("Tex/Sub")).unwrap();
        fs::create_dir_all(root.join(".git")).unwrap();
        fs::write(root.join(".git/x.png"), "x").unwrap();
        mark(&root.join(".git"), "+h");
        fs::write(root.join("Tex/a.png"), "aaa").unwrap();
        fs::write(root.join("Tex/Sub/b.fbx"), "bb").unwrap();
        fs::write(root.join("Tex/c.hda"), "c").unwrap();
        let p = Project::open_in(&root, &tmp.path().join("R"), &tmp.path().join("L")).unwrap();
        let mut c = Catalog::open(&p).unwrap();
        c.sync_all().unwrap();
        T { _tmp: tmp, p, c }
    }

    fn mark(p: &Path, how: &str) {
        assert!(std::process::Command::new("attrib").args(how.split(' ')).arg(p).status().unwrap().success());
    }

    fn names(c: &Catalog) -> Vec<&str> {
        c.entries().keys().map(String::as_str).collect()
    }

    /// After any incremental sync the catalog must equal a fresh full scan, in memory and on disk.
    fn check(t: &mut T) {
        let d = t.c.sync_all().unwrap();
        assert!(d.is_empty(), "incremental sync missed {d:?}");
        assert_eq!(&load(&t.c.db).unwrap(), t.c.entries());
    }

    #[test]
    fn scan_and_reopen() {
        let mut t = setup();
        assert_eq!(names(&t.c), ["Tex", "Tex/Sub", "Tex/Sub/b.fbx", "Tex/a.png", "Tex/c.hda"]);
        assert_eq!(t.c.entries()["Tex/c.hda"].thumb, ThumbState::None);
        check(&mut t);
        let again = Catalog::open(&t.p).unwrap();
        assert_eq!(again.entries(), t.c.entries());
    }

    #[test]
    fn hidden_as_in_the_explorer() {
        let mut t = setup();
        let n = names(&t.c).len();
        let (git, a, sub) = (t.p.abs(".git"), t.p.abs("Tex/a.png"), t.p.abs("Tex/Sub"));
        // Nothing is left out by its name: without the mark it is there.
        mark(&git, "-h");
        assert_eq!(t.c.sync_paths(&[git.clone()]).unwrap().upserted.len(), 2);
        check(&mut t);
        mark(&git, "+h");
        mark(&a, "+h");
        mark(&sub, "+h");
        let d = t.c.sync_paths(&[git.clone(), a.clone(), sub.clone()]).unwrap();
        assert_eq!((d.removed.len(), names(&t.c)), (5, vec!["Tex", "Tex/c.hda"]));
        check(&mut t);
        // What changes inside of a hidden folder means nothing.
        fs::write(t.p.abs(".git/y.png"), "y").unwrap();
        assert!(t.c.sync_paths(&[t.p.abs(".git/y.png")]).unwrap().is_empty());
        // Wanted, but not what belongs to Windows.
        mark(&a, "+h +s");
        t.p.hidden = true;
        t.c.set_skip(&t.p);
        t.c.sync_all().unwrap();
        assert_eq!(names(&t.c).len(), n + 3 - 1);
        assert!(!t.c.entries().contains_key("Tex/a.png"));
        assert_eq!(look(&t.p.abs("Tex"), "G:/Tex", false, true).unwrap().len(), 2);
        assert_eq!(look(&t.p.abs("Tex"), "G:/Tex", false, false).unwrap().len(), 1);
        mark(&a, "-h -s");
        t.c.sync_paths(&[a]).unwrap();
        assert!(t.c.entries().contains_key("Tex/a.png"));
        check(&mut t);
    }

    /// `LOOM_WALK=folder cargo test --release walk_time -- --ignored --nocapture`
    #[test]
    #[ignore]
    fn walk_time() {
        let root = PathBuf::from(std::env::var("LOOM_WALK").unwrap());
        for hidden in [false, true, false, true] {
            let tmp = tempfile::tempdir().unwrap();
            let mut p = Project::open_in(&root, &tmp.path().join("R"), &tmp.path().join("L")).unwrap();
            p.hidden = hidden;
            let mut c = Catalog::open(&p).unwrap();
            let mut ms = vec![];
            for _ in 0..3 {
                let t = std::time::Instant::now();
                c.sync_all().unwrap();
                ms.push(t.elapsed().as_millis());
            }
            println!("hidden {hidden}: {} entries, first {} ms, again {} {} ms", c.entries().len(), ms[0], ms[1], ms[2]);
        }
    }

    #[test]
    fn wildcards() {
        let all = |p: &str, v: &[&str]| v.iter().map(|n| fits(p, n)).collect::<Vec<_>>();
        assert_eq!(all("*.tmp", &["a.tmp", ".tmp", "a.tmp.png", "tmp"]), [true, true, false, false]);
        assert_eq!(all("*_old*", &["a_old", "a_old_b_old.x", "old"]), [true, true, false]);
        assert_eq!(all("v??", &["v01", "v1", "v001"]), [true, false, false]);
        assert_eq!(all("岩*a*b", &["岩ab", "岩xaxbxb", "岩ba"]), [true, true, false]);
        let all = |p: &str, v: &[&str]| v.iter().map(|n| fits_path(p, n)).collect::<Vec<_>>();
        assert_eq!(all("env/*/old", &["env/a/old", "env/old", "env/a/b/old"]), [true, false, false]);
        assert_eq!(all("env/**/*.bak", &["env/a.bak", "env/a/b/c.bak", "a.bak", "env/a"]), [true, true, false, false]);
        assert_eq!(["*", "**/*", "*.*", "/", "*.a", ".git"].map(hides_all), [true, true, true, false, false, false]);
    }

    #[test]
    fn leaving_out_and_rebuilding() {
        let mut t = setup();
        let old = t.c.entries().clone();
        t.c.set_thumb("Tex/a.png", old["Tex/a.png"].key, ThumbState::Ready, None).unwrap();
        t.p.exclude = vec!["*".into(), "?.HDA".into(), "t*/SUB/".into(), " ".into()];
        t.c.set_skip(&t.p);
        assert_eq!(t.c.sync_all().unwrap().removed.len(), 3);
        assert_eq!(names(&t.c), ["Tex", "Tex/a.png"]);
        fs::write(t.p.abs("Tex/Sub/new.png"), "n").unwrap();
        let d = [t.p.abs("Tex/Sub/new.png")];
        assert!(t.c.sync_paths(&d).unwrap().is_empty());
        t.p.exclude.clear();
        // From a text file, which is read again when it is written.
        fs::write(t.p.abs("no.txt"), "*.fbx\n*.hda\n!c.hda\nno.txt\n").unwrap();
        t.p.exclude_file = Some("no.txt".into());
        t.c.set_skip(&t.p);
        t.c.sync_all().unwrap();
        assert_eq!(names(&t.c), ["Tex", "Tex/Sub", "Tex/Sub/new.png", "Tex/a.png", "Tex/c.hda"]);
        assert!(!t.c.skip_changed());
        fs::write(t.p.abs("no.txt"), "Sub/").unwrap();
        assert!(t.c.skip_changed());
        t.c.set_skip(&t.p);
        t.c.sync_all().unwrap();
        assert_eq!(names(&t.c), ["Tex", "Tex/a.png", "Tex/c.hda", "no.txt"]);
        assert!(t.c.sync_paths(&[t.p.abs("Tex/Sub"), t.p.abs("Tex/Sub/new.png")]).unwrap().is_empty());
        fs::remove_file(t.p.abs("no.txt")).unwrap();
        t.p.exclude_file = None;
        t.c.set_skip(&t.p);
        let d = t.c.rebuild().unwrap();
        assert_eq!((d.removed, d.upserted.len()), (vec!["no.txt".to_string()], 6));
        assert_eq!((t.c.entries()["Tex/a.png"].thumb, t.c.entries()["Tex/a.png"].added), (ThumbState::Ready, old["Tex/a.png"].added));
        check(&mut t);
        let v = t.c.forget_thumbs(|_| true).unwrap();
        assert!(v.len() == 1 && v[0].thumb == ThumbState::Pending);
        check(&mut t);
    }

    #[test]
    fn knows_when_files_came() {
        let mut t = setup();
        let old = t.c.entries()["Tex/a.png"].added;
        assert!(old > 0 && t.c.entries()["Tex"].added > 0);
        std::thread::sleep(std::time::Duration::from_millis(30));
        // Written long ago, but new here.
        let f = t.p.abs("Tex/late.png");
        fs::write(&f, "late").unwrap();
        fs::File::options().write(true).open(&f).unwrap().set_modified(UNIX_EPOCH + std::time::Duration::from_secs(1)).unwrap();
        fs::write(t.p.abs("Tex/a.png"), "changed").unwrap();
        fs::rename(t.p.abs("Tex/c.hda"), t.p.abs("c2.hda")).unwrap();
        let c = t.c.entries()["Tex/c.hda"].added;
        t.c.sync_all().unwrap();
        assert!(t.c.entries()["Tex/late.png"].added > old);
        assert_eq!((t.c.entries()["Tex/a.png"].added, t.c.entries()["c2.hda"].added), (old, c));
    }

    #[test]
    fn takes_over_an_older_catalog() {
        let mut t = setup();
        let k = t.c.entries()["Tex/a.png"].key;
        t.c.set_thumb("Tex/a.png", k, ThumbState::Ready, None).unwrap();
        t.c.db.execute_batch("ALTER TABLE entry DROP COLUMN added; PRAGMA user_version=1;").unwrap();
        let mut c = Catalog::open(&t.p).unwrap();
        assert_eq!((c.entries()["Tex/a.png"].thumb, c.entries()["Tex/a.png"].added), (ThumbState::Ready, 0));
        let d = c.sync_all().unwrap();
        assert!(d.removed.is_empty() && d.moved.is_empty() && d.upserted.len() == 5);
        assert!(c.entries()["Tex/a.png"].added > 0 && c.entries()["Tex/a.png"].thumb == ThumbState::Ready);
        assert!(c.sync_all().unwrap().is_empty());
    }

    #[test]
    fn learns_what_an_older_version_did_not_know() {
        let mut t = setup();
        for n in ["a.gif", "b.PSD", "c.hda", "d.ai", "e.PUR"] {
            fs::write(t.p.abs(n), n).unwrap();
        }
        t.c.sync_all().unwrap();
        let seen = |c: &Catalog| ["a.gif", "b.PSD", "c.hda", "Tex", "d.ai", "e.PUR"].map(|n| (c.entries()[n].kind, c.entries()[n].thumb));
        let all = [(Kind::Image, ThumbState::Pending), (Kind::Other, ThumbState::Pending), (Kind::Other, ThumbState::None), (Kind::Dir, ThumbState::None), (Kind::Other, ThumbState::Pending), (Kind::Other, ThumbState::Pending)];
        assert_eq!(seen(&t.c), all);
        t.c.db.execute_batch("UPDATE entry SET kind=3, thumb=0 WHERE kind<>0;").unwrap();
        let mut c = Catalog::open(&t.p).unwrap();
        assert_eq!(seen(&c), all);
        assert!(c.sync_all().unwrap().is_empty());
    }

    #[test]
    fn scenes_have_the_picture_that_maya_saved() {
        let mut t = setup();
        let at = |c: &Catalog, n: &str| (c.entries()[n].thumb, c.entries()[n].is_picture(), c.entries()[n].key);
        let (none, some) = ((ThumbState::None, false), (ThumbState::Pending, true));
        let is = |c: &Catalog, n: &str| { let a = at(c, n); (a.0, a.1) };
        for n in ["Tex/a.ma", "Tex/b.MB", "top.ma"] {
            fs::write(t.p.abs(n), n).unwrap();
        }
        t.c.sync_all().unwrap();
        assert_eq!(["Tex/a.ma", "Tex/b.MB", "top.ma"].map(|n| is(&t.c, n)), [none; 3]);
        // Saved after the scene, and only the picture is told about. One folder is hidden.
        let old = at(&t.c, "Tex/a.ma").2;
        let (a, top) = (t.p.abs("Tex/.mayaSwatches/A.ma.swatch"), t.p.abs("mayaSwatches/top.ma.swatch"));
        for p in [&a, &top, &a.with_file_name("x.png.swatch")] {
            fs::create_dir_all(p.parent().unwrap()).unwrap();
            fs::write(p, "1").unwrap();
        }
        mark(a.parent().unwrap(), "+h");
        t.c.sync_paths(&[a.clone()]).unwrap();
        assert_eq!(["Tex/a.ma", "Tex/b.MB", "top.ma"].map(|n| is(&t.c, n)), [some, none, none]);
        t.c.sync_paths(&[top.clone()]).unwrap();
        assert_eq!(is(&t.c, "top.ma"), some);
        check(&mut t);
        let key = at(&t.c, "Tex/a.ma").2;
        assert_ne!(key, old);
        t.c.set_thumb("Tex/a.ma", key, ThumbState::Ready, Some(Meta::default())).unwrap();
        check(&mut t);
        assert_eq!(Catalog::open(&t.p).unwrap().entries(), t.c.entries());
        // Outside of a project it is the same.
        let dir = t.p.abs("Tex");
        let rel = dir.to_string_lossy().replace('\\', "/");
        let e = look(&dir, &rel, false, false).unwrap().into_iter().find(|e| e.name() == "a.ma").unwrap();
        assert!(e.thumb == ThumbState::Pending && e == entry_at(&e.rel, 0, e.size, (e.mtime, 0), false));
        // Gone, and the scene has none again.
        fs::remove_file(&a).unwrap();
        t.c.sync_paths(&[a]).unwrap();
        assert_eq!(at(&t.c, "Tex/a.ma"), (ThumbState::None, false, old));
        check(&mut t);
    }

    #[test]
    fn looks_into_other_folders() {
        let t = setup();
        let v = look(&t.p.abs("Tex"), "D:/Tex", false, false).unwrap();
        let mut n: Vec<_> = v.iter().map(|e| (e.rel.as_str(), e.thumb)).collect();
        n.sort_by_key(|x| x.0);
        assert_eq!(n, [("D:/Tex/Sub", ThumbState::None), ("D:/Tex/a.png", ThumbState::Pending), ("D:/Tex/c.hda", ThumbState::None)]);
        let v = look(&t.p.abs("Tex"), "G:", true, false).unwrap();
        assert!(v.iter().all(|e| e.online == (e.kind != Kind::Dir) && e.thumb == ThumbState::None));
        assert!(look(&t.p.abs("gone"), "x", false, false).is_err());
    }

    #[test]
    fn add_modify_delete() {
        let mut t = setup();
        let f = t.p.abs("Tex/new.png");
        fs::write(&f, "1").unwrap();
        assert_eq!(t.c.sync_paths(&[f.clone()]).unwrap().upserted.len(), 1);
        let k = t.c.entries()["Tex/new.png"].key;
        t.c.set_thumb("Tex/new.png", k, ThumbState::Ready, None).unwrap().unwrap();
        fs::write(&f, "1234").unwrap();
        t.c.sync_paths(&[f.clone()]).unwrap();
        assert_eq!(t.c.entries()["Tex/new.png"].thumb, ThumbState::Pending);
        assert!(t.c.set_thumb("Tex/new.png", k, ThumbState::Ready, None).unwrap().is_none(), "stale result accepted");
        fs::remove_file(&f).unwrap();
        assert_eq!(t.c.sync_paths(&[f]).unwrap().removed, ["Tex/new.png"]);
        check(&mut t);
    }

    #[test]
    fn rename_keeps_thumbnail() {
        let mut t = setup();
        let k = t.c.entries()["Tex/a.png"].key;
        t.c.set_thumb("Tex/a.png", k, ThumbState::Ready, None).unwrap();
        // File, then its folder, then a letter-case-only change.
        fs::rename(t.p.abs("Tex/a.png"), t.p.abs("Tex/z.png")).unwrap();
        t.c.sync_paths(&[t.p.abs("Tex/a.png"), t.p.abs("Tex/z.png")]).unwrap();
        fs::rename(t.p.abs("Tex"), t.p.abs("Moved")).unwrap();
        t.c.sync_paths(&[t.p.abs("Tex/z.png"), t.p.abs("Tex"), t.p.abs("Moved")]).unwrap();
        fs::rename(t.p.abs("Moved"), t.p.abs("moved")).unwrap();
        t.c.sync_paths(&[t.p.abs("Moved/z.png"), t.p.abs("Moved"), t.p.abs("moved")]).unwrap();
        assert_eq!(names(&t.c), ["moved", "moved/Sub", "moved/Sub/b.fbx", "moved/c.hda", "moved/z.png"]);
        let e = &t.c.entries()["moved/z.png"];
        assert_eq!((e.key, e.thumb), (k, ThumbState::Ready));
        check(&mut t);
    }

    #[test]
    fn folder_tree_added_and_removed() {
        let mut t = setup();
        fs::create_dir_all(t.p.abs("New/Deep")).unwrap();
        fs::write(t.p.abs("New/Deep/x.exr"), "x").unwrap();
        // Only the innermost event arrives.
        t.c.sync_paths(&[t.p.abs("New/Deep/x.exr")]).unwrap();
        assert!(t.c.entries().contains_key("New/Deep/x.exr"));
        fs::remove_dir_all(t.p.abs("New")).unwrap();
        t.c.sync_paths(&[t.p.abs("New/Deep/x.exr"), t.p.abs("New")]).unwrap();
        assert_eq!(t.c.entries().len(), 5);
        check(&mut t);
    }

    #[test]
    fn missing_root_does_not_wipe_catalog() {
        let mut t = setup();
        let away = t.p.root.with_file_name("Away");
        fs::rename(&t.p.root, &away).unwrap();
        assert!(t.c.sync_all().is_err());
        assert!(t.c.sync_paths(&[t.p.abs("Tex/a.png")]).is_err());
        assert_eq!(t.c.entries().len(), 5);
    }

    #[test]
    fn damaged_cache_is_rebuilt() {
        let t = setup();
        let (p, _tmp) = (t.p.clone(), t._tmp);
        drop(t.c);
        fs::write(p.cache_dir.join("catalog.db"), vec![7u8; 9000]).unwrap();
        let mut c = Catalog::open(&p).unwrap();
        assert!(c.entries().is_empty());
        c.sync_all().unwrap();
        assert_eq!(c.entries().len(), 5);
    }

    #[test]
    fn ids_and_paths() {
        let t = setup();
        assert_eq!(t.p.display_path("Tex/a.png", false), "/Tex/a.png");
        assert!(t.p.display_path("Tex/a.png", true).ends_with(r"\Proj\Tex\a.png"));
        assert!(t.p.pref_dir.parent().unwrap().file_name().unwrap().to_string_lossy().starts_with("Proj_"));
        assert!(!t.p.root.join("loom.project.json").exists());
    }
}
