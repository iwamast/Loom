//! Lists the user puts together by hand: shelf, collections, colours and filters of folders,
//! folders outside of the project, and own filters. Each is one small file that cannot be made again.
use crate::marks::{Done, Print, Stamp, Trail, below, print, stamp};
use crate::project::{SortKey, ViewMode, outside, lock, read_json, write_json};
use crate::Entry;
use anyhow::{Context, Result, bail};
use serde::{Deserialize, Serialize, de::DeserializeOwned};
use std::collections::{BTreeMap, HashSet};
use std::ops::Deref;
use std::path::{Path, PathBuf};
use std::time::SystemTime;

const VERSION: u32 = 1;

/// A file or folder that is kept hold of when it moves.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct Place {
    /// Relative to the root, or as `outside` tells.
    pub path: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    print: Print,
    /// Where it lies in the recycle bin, while the app runs.
    #[serde(skip)]
    bin: Option<PathBuf>,
}

impl Place {
    pub fn of(e: &Entry) -> Self {
        Self { path: e.rel.clone(), print: print(e), bin: None }
    }

    /// A folder, or something of which nothing is known.
    pub fn at(path: &str) -> Self {
        Self { path: path.into(), ..Default::default() }
    }

    pub fn is_file(&self) -> bool {
        self.print.is_some()
    }

    pub fn name(&self) -> &str {
        self.path.rsplit('/').next().unwrap()
    }
}

pub trait Kept: Clone + Default + PartialEq + Serialize + DeserializeOwned {
    /// Name of the file, without `.json`.
    const FILE: &'static str;
    /// What messages call it.
    const WHAT: &'static str;
    fn places(&mut self, _: &mut dyn FnMut(&mut Place)) {}
    /// After places changed: two of them may be the same now.
    fn tidy(&mut self) {}
    /// Whether it can hold what lies outside of the project.
    const FAR: bool = false;
}

/// Every edit is on disk when the call returns, and never undoes what another window has written.
#[derive(Default)]
pub struct Store<D> {
    file: PathBuf,
    data: D,
    stamp: Stamp,
    backed_up: bool,
    /// Why the file must not be written.
    locked: Option<String>,
}

impl<D> Deref for Store<D> {
    type Target = D;
    fn deref(&self) -> &D {
        &self.data
    }
}

#[derive(Serialize)]
struct Written<'a, D> {
    version: u32,
    #[serde(flatten)]
    data: &'a D,
}

impl<D: Kept> Store<D> {
    /// Also returns a message for the user when something was wrong with the file.
    pub fn load(dir: &Path) -> (Self, Option<String>) {
        let mut s = Self { file: dir.join(D::FILE).with_extension("json"), data: D::default(), stamp: None, backed_up: false, locked: None };
        let note = s.reload().unwrap_or_else(|e| {
            s.locked = Some(format!("{e:#}"));
            s.locked.clone()
        });
        (s, note)
    }

    fn backup(&self) -> PathBuf {
        self.file.with_extension("bak.json")
    }

    /// Moves a damaged file out of the way (never deletes it) and falls back to the last backup.
    fn reload(&mut self) -> Result<Option<String>> {
        let what = D::WHAT;
        let now = stamp(&self.file);
        let bytes = match std::fs::read(&self.file) {
            Ok(b) => b,
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => {
                crate::home::guard(&self.file)?;
                (self.data, self.stamp) = (D::default(), None);
                return Ok(None);
            }
            Err(e) => return Err(e).with_context(|| format!("{what}を読めません")),
        };
        #[derive(Deserialize)]
        struct Version {
            version: u32,
        }
        let bytes = bytes.strip_prefix(b"\xef\xbb\xbf").unwrap_or(&bytes);
        if serde_json::from_slice::<Version>(bytes).is_ok_and(|v| v.version > VERSION) {
            bail!("{what}は、新しい版の Loom で保存されています");
        }
        if let Ok(d) = serde_json::from_slice(bytes) {
            (self.data, self.stamp) = (d, now);
            return Ok(None);
        }
        let secs = SystemTime::now().duration_since(std::time::UNIX_EPOCH).map_or(0, |d| d.as_secs());
        let aside = self.file.with_extension(format!("broken-{secs}.json"));
        std::fs::rename(&self.file, &aside).with_context(|| format!("壊れた{what}のファイルを退避できません"))?;
        let old: Option<D> = read_json(&self.backup()).ok().flatten();
        let how = if old.is_some() { "前回の控えから戻しました" } else { "控えがないため空から始めます" };
        (self.data, self.stamp) = (old.unwrap_or_default(), None);
        Ok(Some(format!("{what}のファイルが壊れていました。{how}（元のファイル: {}）", aside.display())))
    }

    /// `f` returns nothing when it changed nothing.
    pub fn edit<R>(&mut self, f: impl FnOnce(&mut D) -> Option<R>) -> Result<Option<R>> {
        if let Some(l) = &self.locked {
            bail!("{l}");
        }
        let _lock = lock(&self.file)?;
        if stamp(&self.file) != self.stamp {
            self.reload()?;
        }
        let Some(r) = f(&mut self.data) else { return Ok(None) };
        let what = D::WHAT;
        if !self.backed_up && self.stamp.is_some() {
            std::fs::copy(&self.file, self.backup()).with_context(|| format!("{what}の控えを作れません"))?;
        }
        self.backed_up = true;
        write_json(&self.file, &Written { version: VERSION, data: &self.data }).with_context(|| format!("{what}を保存できません"))?;
        self.stamp = stamp(&self.file);
        Ok(Some(r))
    }

    /// Takes over what another window wrote. Tells whether there was something.
    pub fn refresh(&mut self) -> bool {
        self.locked.is_none() && stamp(&self.file) != self.stamp && self.reload().is_ok()
    }

    fn empty(&mut self) -> bool {
        let mut none = true;
        self.data.places(&mut |_| none = false);
        none
    }

    /// Follows operations of the app itself exactly.
    pub fn apply(&mut self, done: &[Done]) -> Result<bool> {
        if self.empty() {
            return Ok(false);
        }
        let r = self.edit(|d| {
            let mut any = false;
            d.places(&mut |p| {
                for x in done {
                    match x {
                        // What lies in the bin keeps its old path, where something else may be by now.
                        Done::Moved(a, b) if p.bin.is_none() && (D::FAR || !outside(b)) => {
                            if let Some(k) = below(&p.path, a) {
                                p.path = format!("{b}{k}");
                                any = true;
                            }
                        }
                        Done::Binned(rel, at) if p.bin.is_none() && below(&p.path, rel).is_some() => p.bin = Some(at.clone()),
                        Done::Restored(at, _) if p.bin.as_ref() == Some(at) => p.bin = None,
                        _ => {}
                    }
                }
            });
            any.then(|| d.tidy())
        })?;
        Ok(r.is_some())
    }

    /// Takes the places along when files moved.
    pub fn follow(&mut self, t: &Trail) -> Result<bool> {
        if self.empty() {
            return Ok(false);
        }
        let r = self.edit(|d| {
            let mut taken: Option<HashSet<String>> = None;
            let copy = d.clone();
            let (mut any, mut moved) = (false, false);
            d.places(&mut |p| {
                if outside(&p.path) {
                    return;
                }
                let taken = |r: &str| {
                    taken.get_or_insert_with(|| {
                        let mut v = HashSet::new();
                        copy.clone().places(&mut |p| {
                            v.insert(p.path.clone());
                        });
                        v
                    }).contains(r)
                };
                if let Some(n) = t.find(&p.path, p.print, taken) {
                    p.path = n;
                    (any, moved, p.bin) = (true, true, None);
                }
                if let Some(e) = t.fresh(&p.path) {
                    let new = print(e);
                    // Explorer brought it back, rather than something else taking its place.
                    if new == p.print {
                        p.bin = None;
                    } else if p.bin.is_none() {
                        p.print = new;
                        any = true;
                    }
                }
            });
            if moved {
                d.tidy();
            }
            any.then_some(())
        })?;
        Ok(r.is_some())
    }
}

/// Keeps the first of equal places, except for one in the bin whose path is used by another.
fn once<T>(v: &mut Vec<T>, place: impl Fn(&T) -> &Place) {
    let mut seen = HashSet::new();
    v.retain(|x| seen.insert((place(x).path.clone(), place(x).bin.clone())));
}

fn next_id(used: impl Iterator<Item = u64>) -> u64 {
    used.max().unwrap_or(0) + 1
}

/// Takes the element at `from` out and puts it before the one that is now at `to`, or last.
pub fn shift<T>(v: &mut Vec<T>, from: usize, to: usize) -> Option<()> {
    let to = if to > from { to - 1 } else { to }.min(v.len().checked_sub(1)?);
    let x = v.remove(from);
    v.insert(to, x);
    (to != from).then_some(())
}

fn named(name: &str) -> Option<String> {
    Some(name.split_whitespace().collect::<Vec<_>>().join(" ")).filter(|n| !n.is_empty())
}

// ---- shelf ----

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct ShelfItem {
    #[serde(flatten)]
    pub place: Place,
    /// Shown instead of the file name.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub name: Option<String>,
}

/// Start of the path of a line, or a space, between other things on the shelf. No file can be called that.
/// Kept like any other item, so that versions which do not know them lose nothing.
pub const BAR: &str = "::bar";
pub const GAP: &str = "::gap";
/// The project's own folder on the shelf, kept in the same way.
pub const ROOT: &str = "::root";

/// Something that can be started from the shelf, wherever it lies.
pub fn is_program(path: &str) -> bool {
    path.rsplit_once('.').is_some_and(|(_, e)| e.eq_ignore_ascii_case("exe") || e.eq_ignore_ascii_case("lnk"))
}

pub fn is_bar(path: &str) -> bool {
    path.starts_with(BAR) || path.starts_with(GAP)
}

impl ShelfItem {
    pub fn is_bar(&self) -> bool {
        is_bar(&self.place.path)
    }

    /// What it is called where it has to be named.
    pub fn label(&self) -> &str {
        match self.place.path.as_str() {
            p if p.starts_with(BAR) => "区切り棒",
            p if p.starts_with(GAP) => "すき間",
            // As the Explorer writes them: the ending says nothing.
            p if outside(p) && is_program(p) => self.name.as_deref().unwrap_or(&self.place.name()[..self.place.name().len() - 4]),
            _ => self.name.as_deref().unwrap_or(self.place.name()),
        }
    }
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct ShelfTab {
    pub id: u64,
    pub name: String,
    #[serde(default)]
    pub items: Vec<ShelfItem>,
}

#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Shelves {
    pub tabs: Vec<ShelfTab>,
}

impl Kept for Shelves {
    const FILE: &'static str = "shelves";
    const WHAT: &'static str = "シェルフ";
    const FAR: bool = true;
    fn places(&mut self, f: &mut dyn FnMut(&mut Place)) {
        self.tabs.iter_mut().flat_map(|t| &mut t.items).for_each(|i| f(&mut i.place));
    }
    fn tidy(&mut self) {
        self.tabs.iter_mut().for_each(|t| once(&mut t.items, |i| &i.place));
    }
}

impl Shelves {
    pub fn tab(&self, id: u64) -> Option<&ShelfTab> {
        self.tabs.iter().find(|t| t.id == id)
    }

    fn tab_mut(&mut self, id: u64) -> Option<&mut ShelfTab> {
        self.tabs.iter_mut().find(|t| t.id == id)
    }

    pub fn add_tab(&mut self) -> u64 {
        let id = next_id(self.tabs.iter().map(|t| t.id));
        let name = (1..).map(|n| format!("シェルフ {n}")).find(|n| !self.tabs.iter().any(|t| t.name == *n)).unwrap();
        self.tabs.push(ShelfTab { id, name, items: vec![] });
        id
    }

    pub fn rename_tab(&mut self, id: u64, name: &str) -> Option<()> {
        let (t, name) = (self.tab_mut(id)?, named(name)?);
        (std::mem::replace(&mut t.name, name.clone()) != name).then_some(())
    }

    /// Returns how many were not there yet. Without that tab a new one is made; its number comes back too.
    pub fn add(&mut self, tab: u64, at: usize, what: &[Place]) -> Option<(u64, usize)> {
        let id = if self.tab(tab).is_some() { tab } else { self.add_tab() };
        let t = self.tab_mut(id)?;
        let new: Vec<_> = what.iter().filter(|p| !t.items.iter().any(|i| i.place.path == p.path)).cloned().map(|place| ShelfItem { place, name: None }).collect();
        let (n, at) = (new.len(), at.min(t.items.len()));
        t.items.splice(at..at, new);
        (n > 0).then_some((id, n))
    }

    fn free_bar(&self, kind: &str) -> String {
        let used: HashSet<&str> = self.tabs.iter().flat_map(|t| &t.items).map(|i| i.place.path.as_str()).collect();
        (1..).map(|n| format!("{kind}{n}")).find(|p| !used.contains(p.as_str())).unwrap()
    }

    /// `kind`: `BAR` or `GAP`. Returns the tab, which may be new, and the path of what was put there.
    pub fn add_bar(&mut self, tab: u64, at: usize, kind: &str) -> Option<(u64, String)> {
        let path = self.free_bar(kind);
        self.add(tab, at, &[Place::at(&path)]).map(|(id, _)| (id, path))
    }

    /// A line becomes a space, and the other way round.
    pub fn turn_bar(&mut self, tab: u64, path: &str) -> Option<String> {
        let new = self.free_bar(if path.starts_with(BAR) { GAP } else { BAR });
        self.tab_mut(tab)?.items.iter_mut().find(|i| i.is_bar() && i.place.path == path)?.place.path = new.clone();
        Some(new)
    }

    /// An empty name, or the file's own, goes back to the file name.
    pub fn rename(&mut self, tab: u64, path: &str, name: &str) -> Option<()> {
        let i = self.tab_mut(tab)?.items.iter_mut().find(|i| i.place.path == path)?;
        let new = named(name).filter(|n| n != i.place.name());
        (std::mem::replace(&mut i.name, new.clone()) != new).then_some(())
    }

    pub fn remove(&mut self, tab: u64, path: &str) -> Option<(usize, ShelfItem)> {
        let t = self.tab_mut(tab)?;
        let at = t.items.iter().position(|i| i.place.path == path)?;
        Some((at, t.items.remove(at)))
    }

    pub fn put_back(&mut self, tab: u64, at: usize, item: ShelfItem) -> Option<()> {
        let t = self.tab_mut(tab)?;
        if t.items.iter().any(|i| i.place.path == item.place.path) {
            return None;
        }
        t.items.insert(at.min(t.items.len()), item);
        Some(())
    }

    /// Within its tab, or into another one that does not have it yet.
    pub fn move_item(&mut self, from: u64, path: &str, to: u64, at: usize) -> Option<()> {
        if from == to {
            let t = self.tab_mut(from)?;
            let i = t.items.iter().position(|i| i.place.path == path)?;
            return shift(&mut t.items, i, at);
        }
        if self.tab(to)?.items.iter().any(|i| i.place.path == path) {
            return None;
        }
        let (_, item) = self.remove(from, path)?;
        self.put_back(to, at, item)
    }

    pub fn repoint(&mut self, tab: u64, path: &str, to: Place) -> Option<()> {
        let t = self.tab_mut(tab)?;
        if t.items.iter().any(|i| i.place.path == to.path) {
            return None;
        }
        t.items.iter_mut().find(|i| i.place.path == path)?.place = to;
        Some(())
    }
}

// ---- collections ----

fn is_zero(n: &u32) -> bool {
    *n == 0
}

/// What the user has opened, the last one first.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Opened {
    pub files: Vec<Visit>,
    pub dirs: Vec<Visit>,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Visit {
    pub place: Place,
    /// In steps of 100 ns since 1970.
    pub at: i64,
}

impl Kept for Opened {
    const FILE: &'static str = "opened";
    const WHAT: &'static str = "開いたものの記録";
    fn places(&mut self, f: &mut dyn FnMut(&mut Place)) {
        self.files.iter_mut().chain(&mut self.dirs).for_each(|v| f(&mut v.place));
    }
    fn tidy(&mut self) {
        once(&mut self.files, |v| &v.place);
        once(&mut self.dirs, |v| &v.place);
    }
}

impl Opened {
    const MOST: usize = 300;

    pub fn push(&mut self, place: Place, dir: bool, at: i64) {
        let v = if dir { &mut self.dirs } else { &mut self.files };
        v.retain(|o| o.place.path != place.path);
        v.insert(0, Visit { place, at });
        v.truncate(Self::MOST);
    }
}

/// What an automatic collection holds: whatever passes the filters now.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Rule {
    /// The folder to look in; none for the whole project.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub dir: Option<Place>,
    /// Look into sub-folders too.
    #[serde(default)]
    pub deep: bool,
    /// Not all files, but those that were opened, added or changed lately, as the app calls it.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub from: Option<String>,
    /// How long ago at most; 0 for no limit.
    #[serde(default, skip_serializing_if = "is_zero")]
    pub days: u32,
    /// Filters as the app writes them.
    pub filter: serde_json::Value,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Collection {
    pub id: u64,
    pub name: String,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub items: Vec<Place>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub rule: Option<Rule>,
}

#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Collections {
    pub list: Vec<Collection>,
}

impl Kept for Collections {
    const FILE: &'static str = "collections";
    const WHAT: &'static str = "コレクション";
    fn places(&mut self, f: &mut dyn FnMut(&mut Place)) {
        for c in &mut self.list {
            c.items.iter_mut().for_each(&mut *f);
            c.rule.iter_mut().filter_map(|r| r.dir.as_mut()).for_each(&mut *f);
        }
    }
    fn tidy(&mut self) {
        self.list.iter_mut().for_each(|c| once(&mut c.items, |p| p));
    }
}

impl Collections {
    pub fn get(&self, id: u64) -> Option<&Collection> {
        self.list.iter().find(|c| c.id == id)
    }

    pub fn create(&mut self, name: &str, rule: Option<Rule>) -> u64 {
        let id = next_id(self.list.iter().map(|c| c.id));
        let base = named(name).unwrap_or_else(|| "コレクション".into());
        // Two of the same name could not be told apart.
        let name = std::iter::once(base.clone()).chain((2..).map(|n| format!("{base} {n}"))).find(|n| !self.list.iter().any(|c| c.name == *n)).unwrap();
        self.list.push(Collection { id, name, items: vec![], rule });
        id
    }

    pub fn rename(&mut self, id: u64, name: &str) -> Option<()> {
        let name = named(name)?;
        let c = self.list.iter_mut().find(|c| c.id == id)?;
        (std::mem::replace(&mut c.name, name.clone()) != name).then_some(())
    }

    pub fn set_rule(&mut self, id: u64, r: Rule) -> Option<()> {
        let old = self.list.iter_mut().find(|c| c.id == id)?.rule.as_mut()?;
        (std::mem::replace(old, r.clone()) != r).then_some(())
    }

    fn manual(&mut self, id: u64) -> Option<&mut Collection> {
        self.list.iter_mut().find(|c| c.id == id && c.rule.is_none())
    }

    /// Returns how many were not in it yet.
    pub fn add(&mut self, id: u64, what: &[Place]) -> Option<usize> {
        let c = self.manual(id)?;
        let mut have: HashSet<String> = c.items.iter().map(|p| p.path.clone()).collect();
        let n = c.items.len();
        c.items.extend(what.iter().filter(|p| have.insert(p.path.clone())).cloned());
        Some(c.items.len() - n).filter(|n| *n > 0)
    }

    /// Returns them with the places they had.
    pub fn remove(&mut self, id: u64, gone: impl Fn(&str) -> bool) -> Option<Vec<(usize, Place)>> {
        let c = self.manual(id)?;
        let mut out = vec![];
        let old = std::mem::take(&mut c.items);
        for (i, p) in old.into_iter().enumerate() {
            if gone(&p.path) { out.push((i, p)) } else { c.items.push(p) }
        }
        (!out.is_empty()).then_some(out)
    }

    pub fn put_back(&mut self, id: u64, what: &[(usize, Place)]) -> Option<()> {
        let c = self.manual(id)?;
        let have: HashSet<String> = c.items.iter().map(|p| p.path.clone()).collect();
        let mut old = std::mem::take(&mut c.items).into_iter();
        // One pass, or taking back thousands would move the rest thousands of times.
        for (i, p) in what.iter().filter(|x| !have.contains(&x.1.path)) {
            while c.items.len() < *i {
                let Some(o) = old.next() else { break };
                c.items.push(o);
            }
            c.items.push(p.clone());
        }
        c.items.extend(old);
        Some(())
    }

    pub fn delete(&mut self, id: u64) -> Option<(usize, Collection)> {
        let i = self.list.iter().position(|c| c.id == id)?;
        Some((i, self.list.remove(i)))
    }
}

// ---- folders ----

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Colored {
    #[serde(flatten)]
    pub place: Place,
    /// 0xRRGGBB.
    pub color: u32,
}

/// A folder with a picture of its own; what the text means is up to the app.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Signed {
    #[serde(flatten)]
    pub place: Place,
    pub icon: String,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Shown {
    #[serde(flatten)]
    pub place: Place,
    /// Filters offered in this folder and below.
    pub filters: Vec<String>,
}

/// How a folder is shown. What is missing comes from above.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct View {
    #[serde(skip_serializing_if = "Option::is_none")]
    pub view: Option<ViewMode>,
    /// The pictures of a texture are one item. It goes with the view.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub sets: Option<bool>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub size: Option<f32>,
    /// And whether it goes down.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub sort: Option<(SortKey, bool)>,
    /// Columns of the list.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub columns: Option<Vec<String>>,
    /// Widths of the columns that the user has changed. They go with the columns.
    #[serde(skip_serializing_if = "BTreeMap::is_empty")]
    pub widths: BTreeMap<String, f32>,
}

impl View {
    fn is_empty(&self) -> bool {
        *self == Self::default()
    }

    /// What `o` has replaces what is here.
    fn take(&mut self, o: Self) {
        self.view = o.view.or(self.view);
        self.sets = o.sets.or(self.sets);
        self.size = o.size.or(self.size);
        self.sort = o.sort.or(self.sort);
        if o.columns.is_some() {
            (self.columns, self.widths) = (o.columns, o.widths);
        }
    }

    fn drop(&mut self, what: Seen) {
        match what {
            Seen::View => (self.view, self.sets) = (None, None),
            Seen::Size => self.size = None,
            Seen::Sort => self.sort = None,
            Seen::Columns => (self.columns, self.widths) = Default::default(),
            Seen::Filters => {}
        }
    }

    fn has(&self, what: Seen) -> bool {
        match what {
            Seen::View => self.view.is_some() || self.sets.is_some(),
            Seen::Size => self.size.is_some(),
            Seen::Sort => self.sort.is_some(),
            Seen::Columns => self.columns.is_some(),
            Seen::Filters => false,
        }
    }
}

/// What can be remembered for each folder, or for all of them together.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Seen {
    Size,
    View,
    Columns,
    Sort,
    Filters,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Viewed {
    #[serde(flatten)]
    pub place: Place,
    #[serde(flatten)]
    pub view: View,
}

#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Folders {
    pub colors: Vec<Colored>,
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub icons: Vec<Signed>,
    pub shown: Vec<Shown>,
    pub views: Vec<Viewed>,
    /// For all folders without a setting of their own.
    #[serde(skip_serializing_if = "View::is_empty")]
    pub common: View,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub common_filters: Option<Vec<String>>,
    /// Folders of the tree in the user's order. Those of one parent count among themselves.
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub order: Vec<Place>,
}

/// `dir` and the folders above it, up to the root.
fn upwards(dir: &str) -> impl Iterator<Item = &str> {
    std::iter::successors(Some(dir), |d| (!d.is_empty()).then(|| d.rsplit_once('/').map_or("", |(d, _)| d)))
}

impl Kept for Folders {
    const FILE: &'static str = "folders";
    const WHAT: &'static str = "フォルダの設定";
    fn places(&mut self, f: &mut dyn FnMut(&mut Place)) {
        self.colors.iter_mut().for_each(|c| f(&mut c.place));
        self.icons.iter_mut().for_each(|c| f(&mut c.place));
        self.shown.iter_mut().for_each(|c| f(&mut c.place));
        self.views.iter_mut().for_each(|c| f(&mut c.place));
        self.order.iter_mut().for_each(f);
    }
    fn tidy(&mut self) {
        once(&mut self.colors, |c| &c.place);
        once(&mut self.icons, |c| &c.place);
        once(&mut self.shown, |c| &c.place);
        once(&mut self.views, |c| &c.place);
        once(&mut self.order, |c| c);
    }
}

impl Folders {
    pub fn color(&self, dir: &str) -> Option<u32> {
        self.colors.iter().find(|c| c.place.path == dir).map(|c| c.color)
    }

    pub fn set_color(&mut self, dirs: &[String], color: Option<u32>) -> Option<()> {
        let before = self.colors.clone();
        self.colors.retain(|c| !dirs.contains(&c.place.path));
        if let Some(color) = color {
            self.colors.extend(dirs.iter().map(|d| Colored { place: Place::at(d), color }));
        }
        (self.colors != before).then_some(())
    }

    pub fn icon(&self, dir: &str) -> Option<&str> {
        self.icons.iter().find(|c| c.place.path == dir).map(|c| c.icon.as_str())
    }

    pub fn set_icon(&mut self, dirs: &[String], icon: Option<&str>) -> Option<()> {
        let before = self.icons.clone();
        self.icons.retain(|c| !dirs.contains(&c.place.path));
        if let Some(icon) = icon {
            self.icons.extend(dirs.iter().map(|d| Signed { place: Place::at(d), icon: icon.into() }));
        }
        (self.icons != before).then_some(())
    }

    /// The filters of `dir`, and the folder at or above it that says so.
    pub fn shown(&self, dir: &str) -> Option<(&str, &[String])> {
        upwards(dir).find_map(|d| self.shown.iter().find(|s| s.place.path == d)).map(|s| (s.place.path.as_str(), s.filters.as_slice()))
    }

    /// The nearest setting at or above `dir`, else the common one. `each`: what folders have of their own.
    pub fn view(&self, dir: &str, each: impl Fn(Seen) -> bool) -> View {
        let mut v = self.common.clone();
        let up: Vec<_> = upwards(dir).filter_map(|d| self.views.iter().find(|s| s.place.path == d)).collect();
        for o in up.into_iter().rev() {
            let mut o = o.view.clone();
            [Seen::View, Seen::Size, Seen::Sort, Seen::Columns].into_iter().filter(|s| !each(*s)).for_each(|s| o.drop(s));
            v.take(o);
        }
        v
    }

    /// The folder at or above `dir` that decides on `what`.
    pub fn view_from(&self, dir: &str, what: Seen) -> Option<&str> {
        if what == Seen::Filters {
            return self.shown(dir).map(|s| s.0);
        }
        upwards(dir).find_map(|d| self.views.iter().find(|s| s.place.path == d && s.view.has(what))).map(|s| s.place.path.as_str())
    }

    /// `dir`: none for all folders.
    pub fn set_view(&mut self, dir: Option<&str>, v: View) -> Option<()> {
        let to = match dir {
            None => &mut self.common,
            Some(d) => {
                if !self.views.iter().any(|s| s.place.path == d) {
                    self.views.push(Viewed { place: Place::at(d), view: View::default() });
                }
                &mut self.views.iter_mut().find(|s| s.place.path == d)?.view
            }
        };
        let old = to.clone();
        to.take(v);
        (*to != old).then_some(())
    }

    /// The folder follows the one above again.
    pub fn drop_view(&mut self, dir: &str, what: Seen) -> Option<()> {
        if what == Seen::Filters {
            return self.set_shown(dir, None);
        }
        let i = self.views.iter().position(|s| s.place.path == dir && s.view.has(what))?;
        self.views[i].view.drop(what);
        if self.views[i].view.is_empty() {
            self.views.remove(i);
        }
        Some(())
    }

    /// `all`: every folder with this parent, in the new order.
    pub fn set_order(&mut self, all: &[String]) -> Option<()> {
        let parent = |p: &str| p.rsplit_once('/').map_or(String::new(), |(d, _)| d.to_string());
        let of = parent(all.first()?);
        self.order.retain(|p| parent(&p.path) != of || p.bin.is_some());
        self.order.extend(all.iter().map(|p| Place::at(p)));
        Some(())
    }

    pub fn set_shown(&mut self, dir: &str, filters: Option<Vec<String>>) -> Option<()> {
        let i = self.shown.iter().position(|s| s.place.path == dir);
        match (i, filters) {
            (Some(i), None) => drop(self.shown.remove(i)),
            (Some(i), Some(f)) => self.shown[i].filters = f,
            (None, Some(filters)) => self.shown.push(Shown { place: Place::at(dir), filters }),
            (None, None) => return None,
        }
        Some(())
    }
}

/// Saved tabs of the browser.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Space {
    pub id: u64,
    pub name: String,
    /// A single tab, and not all that were open.
    pub one: bool,
    pub tabs: Vec<crate::TabPref>,
    pub at: usize,
}

#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Spaces {
    pub list: Vec<Space>,
}

impl Kept for Spaces {
    const FILE: &'static str = "spaces";
    const WHAT: &'static str = "ワークスペース";
    fn places(&mut self, f: &mut dyn FnMut(&mut Place)) {
        for p in self.list.iter_mut().flat_map(|s| &mut s.tabs).flat_map(|t| &mut t.panes) {
            let mut at = Place::at(&p.folder);
            f(&mut at);
            p.folder = at.path;
        }
    }
}

impl Spaces {
    pub fn get(&self, id: u64) -> Option<&Space> {
        self.list.iter().find(|s| s.id == id)
    }

    pub fn get_mut(&mut self, id: u64) -> Option<&mut Space> {
        self.list.iter_mut().find(|s| s.id == id)
    }

    /// With a number of its own.
    pub fn add(&mut self, s: Space) -> u64 {
        let id = self.list.iter().map(|s| s.id).max().unwrap_or(0) + 1;
        self.list.push(Space { id, ..s });
        id
    }
}

/// What the user leaves out of the catalog: names, and folders as paths from the root.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Excluded {
    pub names: Vec<String>,
    /// A text file that says it as a `.gitignore` does: from the root with `/`, or a whole path.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub file: Option<String>,
}

impl Kept for Excluded {
    const FILE: &'static str = "excluded";
    const WHAT: &'static str = "除外の設定";
}

/// Folders outside of the project, as `outside` paths.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct External {
    pub dirs: Vec<String>,
}

impl Kept for External {
    const FILE: &'static str = "external";
    const WHAT: &'static str = "外部フォルダの登録";
}

impl External {
    /// The registered folder that `rel` is or lies in.
    pub fn root_of(&self, rel: &str) -> Option<&str> {
        let low = |s: &str| s.to_lowercase();
        self.dirs.iter().filter(|d| below(&low(rel), &low(d)).is_some()).max_by_key(|d| d.len()).map(String::as_str)
    }
}

// ---- own filters ----

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Look {
    Name,
    Kind,
    Tag,
    Size,
    Time,
    Res,
    Tris,
    /// Only of materials of Unreal: the path there, and the name of the texture that is shown.
    Place,
    Texture,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Cond {
    pub look: Look,
    /// The second of its two ways to compare: without it, below it, or longer ago.
    #[serde(default)]
    pub other: bool,
    pub value: String,
}

#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct MyFilter {
    pub id: u64,
    pub name: String,
    pub color: u32,
    /// One condition is enough.
    pub any: bool,
    pub conds: Vec<Cond>,
}

/// For all projects.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct MyFilters {
    pub list: Vec<MyFilter>,
    /// Numbers are never used twice, since folders refer to them.
    pub last: u64,
}

impl Kept for MyFilters {
    const FILE: &'static str = "filters";
    const WHAT: &'static str = "マイフィルタ";
}

/// The same for materials of Unreal.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(transparent)]
pub struct UeFilters(pub MyFilters);

impl Kept for UeFilters {
    const FILE: &'static str = "ue_filters";
    const WHAT: &'static str = "マテリアルのマイフィルタ";
}

impl MyFilters {
    /// Replaces the one with the same number, or adds it.
    pub fn put(&mut self, mut f: MyFilter) -> u64 {
        match self.list.iter_mut().find(|o| o.id == f.id && f.id != 0) {
            Some(o) => *o = f.clone(),
            None => {
                self.last = self.last.max(self.list.iter().map(|f| f.id).max().unwrap_or(0)) + 1;
                f.id = self.last;
                self.list.push(f.clone());
            }
        }
        f.id
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{Catalog, Project};
    use std::fs;

    struct T {
        _tmp: tempfile::TempDir,
        p: Project,
        c: Catalog,
    }

    fn setup() -> T {
        let tmp = tempfile::tempdir().unwrap();
        let root = tmp.path().join("Proj");
        for (f, t) in [("Tex/a.png", "aaa"), ("Tex/b.png", "bbbb"), ("Tex/Sub/c.fbx", "c")] {
            fs::create_dir_all(root.join(f).parent().unwrap()).unwrap();
            fs::write(root.join(f), t).unwrap();
        }
        let p = Project::open_in(&root, &tmp.path().join("R"), &tmp.path().join("L")).unwrap();
        let mut c = Catalog::open(&p).unwrap();
        c.sync_all().unwrap();
        T { _tmp: tmp, p, c }
    }

    impl T {
        fn place(&self, r: &str) -> Place {
            Place::of(&self.c.entries()[r])
        }
        fn sync<D: Kept>(&mut self, s: &mut Store<D>) {
            let d = self.c.sync_all().unwrap();
            s.follow(&Trail::new(&d.moved, &d.upserted, self.c.entries())).unwrap();
        }
    }

    fn paths(s: &Shelves) -> Vec<Vec<&str>> {
        s.tabs.iter().map(|t| t.items.iter().map(|i| i.place.path.as_str()).collect()).collect()
    }

    #[test]
    fn views_come_from_above() {
        let mut f = Folders::default();
        let list = View { view: Some(ViewMode::List), ..Default::default() };
        f.set_view(Some("A"), list.clone()).unwrap();
        f.set_view(Some("A/B"), View { size: Some(150.0), ..Default::default() }).unwrap();
        f.set_view(None, View { size: Some(100.0), view: Some(ViewMode::Tile), ..Default::default() }).unwrap();
        assert!(f.set_view(Some("A"), list).is_none());
        let v = f.view("A/B/C", |_| true);
        assert_eq!((v.view, v.size, v.sort), (Some(ViewMode::List), Some(150.0), None));
        assert_eq!((f.view_from("A/B/C", Seen::View), f.view_from("Z", Seen::View)), (Some("A"), None));
        // The same for all folders: what they have of their own is kept, but not used.
        assert_eq!(f.view("A/B/C", |s| s != Seen::View).view, Some(ViewMode::Tile));
        f.drop_view("A/B", Seen::Size).unwrap();
        assert_eq!((f.view("A/B/C", |_| true).size, f.views.len()), (Some(100.0), 1));
        f.set_order(&["A/y".into(), "A/x".into()]).unwrap();
        f.set_order(&["B".into(), "A".into()]).unwrap();
        f.set_order(&["A/x".into(), "A/y".into()]).unwrap();
        assert_eq!(f.order.iter().map(|p| p.path.as_str()).collect::<Vec<_>>(), ["B", "A", "A/x", "A/y"]);
        let text = serde_json::to_string(&f).unwrap();
        assert_eq!(serde_json::from_str::<Folders>(&text).unwrap(), f);
    }

    #[test]
    fn lines_on_the_shelf_are_items_to_older_versions() {
        /// As version 0 up to step 4-5 reads and writes it.
        #[derive(Serialize, Deserialize)]
        struct Old {
            tabs: Vec<OldTab>,
        }
        #[derive(Serialize, Deserialize)]
        struct OldTab {
            id: u64,
            name: String,
            items: Vec<OldItem>,
        }
        #[derive(Serialize, Deserialize)]
        struct OldItem {
            path: String,
            #[serde(default, skip_serializing_if = "Option::is_none")]
            print: Print,
            #[serde(default, skip_serializing_if = "Option::is_none")]
            name: Option<String>,
        }
        let mut s = Shelves::default();
        let (t, a) = s.add_bar(0, 0, BAR).unwrap();
        s.add(t, usize::MAX, &[Place::at("A")]).unwrap();
        let (_, b) = s.add_bar(t, 1, BAR).unwrap();
        assert!(a != b);
        let g = s.turn_bar(t, &a).unwrap();
        assert!(g.starts_with(GAP) && s.turn_bar(t, "A").is_none());
        let two = s.add_tab();
        s.move_item(t, &b, two, 0).unwrap();
        let old: Old = serde_json::from_str(&serde_json::to_string(&s).unwrap()).unwrap();
        assert_eq!(old.tabs[0].items.len(), 2);
        assert_eq!(serde_json::from_str::<Shelves>(&serde_json::to_string(&old).unwrap()).unwrap(), s);
    }

    #[test]
    fn shelf_edits_are_saved_and_two_windows_keep_each_others() {
        let t = setup();
        let (mut a, _) = Store::<Shelves>::load(&t.p.pref_dir);
        let (mut b, _) = Store::<Shelves>::load(&t.p.pref_dir);
        let v = [t.place("Tex"), t.place("Tex/a.png"), t.place("Tex/b.png")];
        assert_eq!(a.edit(|s| s.add(0, 9, &v)).unwrap(), Some((1, 3)));
        assert_eq!(b.edit(|s| s.add(1, 0, &v[1..2])).unwrap(), None); // there already
        let two = b.edit(|s| Some(s.add_tab())).unwrap().unwrap();
        assert_eq!(a.edit(|s| s.move_item(1, "Tex", two, 0)).unwrap(), Some(()));
        a.edit(|s| s.move_item(1, "Tex/b.png", 1, 0)).unwrap().unwrap();
        a.edit(|s| s.rename(1, "Tex/b.png", " 苔 ")).unwrap().unwrap();
        a.edit(|s| s.rename_tab(two, "")).unwrap();
        let (c, note) = Store::<Shelves>::load(&t.p.pref_dir);
        assert!(note.is_none());
        assert_eq!(paths(&c), [vec!["Tex/b.png", "Tex/a.png"], vec!["Tex"]]);
        assert_eq!((c.tabs[0].items[0].label(), c.tabs[1].name.as_str()), ("苔", "シェルフ 2"));
        let (at, i) = a.edit(|s| s.remove(1, "Tex/b.png")).unwrap().unwrap();
        a.edit(|s| s.put_back(1, at, i.clone())).unwrap().unwrap();
        assert_eq!(paths(&a)[0], ["Tex/b.png", "Tex/a.png"]);
        assert!(a.edit(|s| s.put_back(1, at, i.clone())).unwrap().is_none());
    }

    #[test]
    fn places_follow_moves() {
        let mut t = setup();
        let (mut s, _) = Store::<Shelves>::load(&t.p.pref_dir);
        s.edit(|x| x.add(0, 0, &[t.place("Tex"), t.place("Tex/Sub/c.fbx"), t.place("Tex/a.png")])).unwrap();
        // Outside of the app: a folder and a file.
        fs::rename(t.p.abs("Tex"), t.p.abs("New")).unwrap();
        t.sync(&mut s);
        assert_eq!(paths(&s)[0], ["New", "New/Sub/c.fbx", "New/a.png"]);
        fs::rename(t.p.abs("New/a.png"), t.p.abs("z.png")).unwrap();
        t.sync(&mut s);
        assert_eq!(paths(&s)[0][2], "z.png");
        // By the app.
        s.apply(&[Done::Moved("New/Sub".into(), "Sub2".into())]).unwrap();
        assert_eq!(paths(&s)[0][1], "Sub2/c.fbx");
        assert_eq!(paths(&Store::<Shelves>::load(&t.p.pref_dir).0), paths(&s));
    }

    #[test]
    fn replaced_and_taken_back() {
        let t = setup();
        let (mut s, _) = Store::<Collections>::load(&t.p.pref_dir);
        let id = s.edit(|c| Some(c.create("x", None))).unwrap().unwrap();
        s.edit(|c| c.add(id, &[t.place("Tex/a.png"), t.place("Tex/b.png")])).unwrap();
        // a takes the place of b, and that is undone.
        let bin = PathBuf::from("bin1");
        s.apply(&[Done::Binned("Tex/b.png".into(), bin.clone()), Done::Moved("Tex/a.png".into(), "Tex/b.png".into())]).unwrap();
        let now = |s: &Collections| s.list[0].items.iter().map(|p| p.path.clone()).collect::<Vec<_>>();
        assert_eq!(now(&s), ["Tex/b.png", "Tex/b.png"]);
        s.apply(&[Done::Moved("Tex/b.png".into(), "Tex/a.png".into()), Done::Restored(bin, "Tex/b.png".into())]).unwrap();
        assert_eq!(now(&s), ["Tex/a.png", "Tex/b.png"]);
        s.apply(&[Done::Moved("Tex/b.png".into(), "q.png".into())]).unwrap();
        assert_eq!(now(&s), ["Tex/a.png", "q.png"]);
    }

    #[test]
    fn collections() {
        let mut c = Collections::default();
        let (a, b) = (c.create("木", None), c.create("木", None));
        assert_eq!((c.list[0].name.as_str(), c.list[1].name.as_str()), ("木", "木 2"));
        let v: Vec<_> = (0..6).map(|i| Place::at(&i.to_string())).collect();
        assert_eq!(c.add(a, &v), Some(6));
        assert_eq!(c.add(a, &v), None);
        let out = c.remove(a, |p| ["1", "2", "5"].contains(&p)).unwrap();
        c.add(a, &[Place::at("new")]);
        c.put_back(a, &out).unwrap();
        assert_eq!(c.list[0].items.iter().map(|p| p.path.as_str()).collect::<Vec<_>>(), ["0", "1", "2", "3", "4", "5", "new"]);
        let auto = c.create("自動", Some(Rule { dir: None, deep: false, from: None, days: 0, filter: serde_json::json!({"text": "x"}) }));
        assert!(c.add(auto, &v).is_none() && c.remove(auto, |_| true).is_none());
        assert_eq!(c.delete(b).unwrap().0, 1);
        assert!(c.rename(a, "  ").is_none() && c.rename(a, "森").is_some());
    }

    #[test]
    fn filters_come_from_above() {
        let mut f = Folders::default();
        let v = |s: &[&str]| s.iter().map(|x| x.to_string()).collect::<Vec<_>>();
        assert!(f.shown("a/b").is_none());
        f.set_shown("", Some(v(&["mesh"])));
        f.set_shown("a", Some(v(&["texture"])));
        assert_eq!(f.shown("a/b/c").unwrap(), ("a", &v(&["texture"])[..]));
        assert_eq!(f.shown("ab").unwrap().0, "");
        f.set_shown("a", None).unwrap();
        assert_eq!(f.shown("a/b").unwrap().0, "");
        f.set_color(&v(&["a", "b"]), Some(1));
        f.set_color(&v(&["a"]), Some(2));
        assert_eq!((f.color("a"), f.color("b"), f.color("c")), (Some(2), Some(1), None));
        assert!(f.set_color(&v(&["b"]), None).is_some() && f.color("b").is_none() && f.set_color(&v(&["b"]), None).is_none());
        assert!(!serde_json::to_string(&f).unwrap().contains("icons"));
        f.set_icon(&v(&["a", "b"]), Some("glyph:E80F")).unwrap();
        assert!(f.set_icon(&v(&["a"]), Some("glyph:E80F")).is_none_or(|_| f.icons.len() == 2));
        f.set_icon(&v(&["a"]), None).unwrap();
        assert_eq!((f.icon("a"), f.icon("b")), (None, Some("glyph:E80F")));
    }

    #[test]
    fn damaged_and_newer_files() {
        let d = tempfile::tempdir().unwrap();
        let (mut s, _) = Store::<External>::load(d.path());
        s.edit(|e| Some(e.dirs.push("D:/x".into()))).unwrap();
        let (mut s, _) = Store::<External>::load(d.path());
        s.edit(|e| Some(e.dirs.push("D:/y".into()))).unwrap(); // the first change makes the backup
        fs::write(d.path().join("external.json"), "{").unwrap();
        let (s, note) = Store::<External>::load(d.path());
        assert!(note.unwrap().contains("控えから戻しました") && s.dirs == ["D:/x"]);
        fs::write(d.path().join("external.json"), r#"{"version":9,"dirs":["E:"]}"#).unwrap();
        let (mut s, note) = Store::<External>::load(d.path());
        assert!(note.is_some() && s.edit(|e| Some(e.dirs.clear())).is_err());
        assert!(fs::read_to_string(d.path().join("external.json")).unwrap().contains("E:"));
        assert_eq!(External { dirs: vec!["D:/a".into(), "D:/a/b".into()] }.root_of("d:/A/b/c"), Some("D:/a/b"));
    }

    #[test]
    fn programs_and_the_root() {
        let mut s = Shelves::default();
        let exe = "C:/Program Files/Tool X/Tool.EXE";
        let v: Vec<_> = [ROOT, exe, "//srv/a/b.lnk", "Tex/in.exe"].into_iter().map(Place::at).collect();
        let (id, _) = s.add(0, 0, &v).unwrap();
        assert_eq!(s.tabs[0].items.iter().map(|i| i.label()).collect::<Vec<_>>(), [ROOT, "Tool", "b", "in.exe"]);
        s.rename(id, exe, "道具").unwrap();
        // A version that does not know them writes them back as they were.
        let old = r#"{"version":1,"tabs":[{"id":1,"name":"a","items":[{"path":"::root","name":"P"},{"path":"C:/x/y.lnk"},{"path":"Tex"}]}]}"#;
        let d = tempfile::tempdir().unwrap();
        fs::write(d.path().join("shelves.json"), old).unwrap();
        let (mut k, note) = Store::<Shelves>::load(d.path());
        assert!(note.is_none());
        let gone = [("Tex".to_string(), "T2".to_string())];
        k.follow(&Trail::new(&gone, &[], &Default::default())).unwrap();
        assert_eq!(k.tabs[0].items.iter().map(|i| i.place.path.as_str()).collect::<Vec<_>>(), [ROOT, "C:/x/y.lnk", "T2"]);
        assert!(is_program("a/b.LNK") && !is_program("exe") && !is_program("a.exe.txt"));
    }
}
