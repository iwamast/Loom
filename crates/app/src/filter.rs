//! Searching, filtering and sorting the catalog.
use crate::listing::{self, Entries, natural};
use loom_catalog::{Cond, Entry, Kind, Look, Marks, MyFilter, Scope, SortKey};
use serde::{Deserialize, Serialize};
use std::cell::RefCell;
use std::cmp::Ordering;
use std::collections::{BTreeMap, BTreeSet, HashMap};
use std::ops::Bound;
use unicode_normalization::UnicodeNormalization;

/// Longest side of an image, in pixels.
pub const RES: [&str; 5] = ["〜512", "1K（513〜1024）", "2K（1025〜2048）", "4K（2049〜4096）", "4K 超（8K など）"];
/// Triangles of a mesh.
pub const TRIS: [&str; 4] = ["〜1,000", "1,000〜1 万", "1 万〜10 万", "10 万〜"];
pub const KINDS: [&str; 5] = ["メッシュ", "テクスチャ", "HDA", "SBSAR", "その他"];
/// The same in files.
pub const KIND_IDS: [&str; 5] = ["mesh", "texture", "hda", "sbsar", "other"];
pub const SIZES: [&str; 4] = ["〜1 MB", "1〜10 MB", "10〜100 MB", "100 MB〜"];
/// Counted back from now; choosing two means the longer one.
pub const TIMES: [&str; 5] = ["今日", "7 日以内", "30 日以内", "1 年以内", "1 年より前"];
const MB: u64 = 1 << 20;
/// File times count in steps of 100 ns.
pub const DAY: i64 = 86_400 * 10_000_000;

/// Extensions of `KINDS`, until the user changes them. The last one is whatever is left.
///
/// This only sorts files. What there can be pictures of is another matter: see `Kind::of`.
const EXTS: [&[&str]; 4] = [&["fbx", "obj", "bgeo", "bgeo.sc", "geo"], &["jpg", "jpeg", "png", "tga", "tif", "tiff", "exr", "hdr", "gif"], &["hda", "hdanc", "hdalc", "otl"], &["sbsar", "sbs"]];

/// Lists of extensions that the user changed, by the ids of `KIND_IDS`.
pub type Exts = BTreeMap<String, Vec<String>>;

/// Extensions of up to two parts, and which of `KINDS` they mean.
#[derive(Default)]
struct Table {
    of: HashMap<String, u8>,
    /// Some have two parts.
    double: bool,
}

thread_local! {
    static TABLE: RefCell<Table> = RefCell::new(table(&Exts::new()));
}

/// An extension as it is kept: `*.GLB` and `ｇｌｂ` are `glb`. Nothing if it cannot be one.
pub fn clean_ext(s: &str) -> Option<String> {
    let v = fold(s.trim()).trim_start_matches('*').trim_start_matches('.').to_string();
    let ok = !v.is_empty() && v.len() <= 40 && v.split('.').count() <= 2 && v.split('.').all(|p| !p.is_empty()) && !v.contains(|c: char| c.is_whitespace() || c.is_control() || r#"\/:*?"<>|"#.contains(c));
    ok.then_some(v)
}

/// The extensions of each filter. One belongs to one filter only: to a list that was changed rather than to a first one.
pub fn exts_of(own: &Exts) -> [Vec<String>; 4] {
    let mut seen = BTreeSet::new();
    let mut out: [Vec<String>; 4] = Default::default();
    for changed in [true, false] {
        for (i, first) in EXTS.iter().enumerate() {
            let v: Vec<String> = match own.get(KIND_IDS[i]) {
                Some(v) if changed => v.iter().filter_map(|x| clean_ext(x)).collect(),
                None if !changed => first.iter().map(|x| x.to_string()).collect(),
                _ => continue,
            };
            out[i] = v.into_iter().filter(|x| seen.insert(x.clone())).collect();
        }
    }
    out
}

/// Gives an extension to a filter, and takes it from the one that had it, whose number comes back.
pub fn give_ext(own: &mut Exts, kind: usize, ext: &str) -> Option<usize> {
    let mut v = exts_of(own);
    let old = v.iter().position(|l| l.iter().any(|x| x == ext));
    if old != Some(kind) {
        v.iter_mut().for_each(|l| l.retain(|x| x != ext));
        v[kind].push(ext.into());
    }
    keep(own, v);
    old
}

pub fn take_ext(own: &mut Exts, kind: usize, ext: &str) {
    let mut v = exts_of(own);
    v[kind].retain(|x| x != ext);
    keep(own, v);
}

/// The first extensions of a filter again, also those that others have got since.
pub fn first_exts(own: &mut Exts, kind: usize) {
    let mut v = exts_of(own);
    v.iter_mut().for_each(|l| l.retain(|x| !EXTS[kind].contains(&x.as_str())));
    v[kind] = EXTS[kind].iter().map(|x| x.to_string()).collect();
    keep(own, v);
}

/// Only what differs, so that filters nobody changed can learn new extensions later.
fn keep(own: &mut Exts, v: [Vec<String>; 4]) {
    own.retain(|k, _| !KIND_IDS[..4].contains(&k.as_str()));
    for (i, l) in v.into_iter().enumerate().filter(|(i, l)| l != EXTS[*i]) {
        own.insert(KIND_IDS[i].into(), l);
    }
}

fn table(own: &Exts) -> Table {
    let of: HashMap<_, _> = exts_of(own).into_iter().enumerate().flat_map(|(i, v)| v.into_iter().map(move |x| (x, i as u8))).collect();
    Table { double: of.keys().any(|x| x.contains('.')), of }
}

/// From now on files are sorted by these.
pub fn use_exts(own: &Exts) {
    TABLE.set(table(own));
}

/// Which of `KINDS` a file is; none for folders.
pub fn kind_of(e: &Entry) -> Option<usize> {
    if e.kind == Kind::Dir {
        return None;
    }
    Some(TABLE.with_borrow(|t| kind_in(t, e.name())))
}

fn kind_in(t: &Table, name: &str) -> usize {
    let find = |x: &str| {
        // Asked for every file at once: nothing is put on the heap for the usual ones.
        let mut b = [0u8; 40];
        if let (true, Some(b)) = (x.is_ascii(), b.get_mut(..x.len())) {
            b.copy_from_slice(x.as_bytes());
            b.make_ascii_lowercase();
            return t.of.get(std::str::from_utf8(b).unwrap()).copied();
        }
        t.of.get(&fold(x)).copied()
    };
    let Some((rest, last)) = name.rsplit_once('.') else { return 4 };
    let two = rest.rsplit_once('.').filter(|_| t.double).and_then(|(r, _)| find(&name[r.len() + 1..]));
    two.or_else(|| find(last)).map_or(4, usize::from)
}

/// Now, and how much of today is over.
pub fn clock() -> (i64, i64) {
    let now = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map_or(0, |d| (d.as_nanos() / 100) as i64);
    let t = unsafe { windows::Win32::System::SystemInformation::GetLocalTime() };
    (now, (t.wHour as i64 * 3600 + t.wMinute as i64 * 60 + t.wSecond as i64) * 10_000_000)
}

/// What to show. In the masks a bit stands for one choice; none set means no restriction.
#[derive(Clone, Default, PartialEq, Debug, Serialize, Deserialize)]
#[serde(default)]
pub struct Filter {
    pub text: String,
    pub kinds: u8,
    pub res: u8,
    pub tris: u8,
    pub sizes: u8,
    pub times: u8,
    /// All of these must be there.
    pub tags: BTreeSet<String>,
    /// Own filters that are on, all of which must agree.
    pub my: Vec<MyFilter>,
}

/// Whether an own filter needs what the thumbnail worker finds out.
pub fn by_meta(f: &MyFilter) -> bool {
    f.conds.iter().any(|c| matches!(c.look, Look::Res | Look::Tris))
}

impl Filter {
    pub fn active(&self) -> bool {
        !self.text.trim().is_empty() || !self.tags.is_empty() || !self.my.is_empty() || self.by_type()
    }

    /// How many filters are on besides the text.
    pub fn count(&self) -> usize {
        self.kinds.count_ones() as usize + self.tags.len() + self.my.len() + [self.res, self.tris, self.sizes, self.times].iter().filter(|x| **x != 0).count()
    }

    /// Turns everything off but the text.
    pub fn clear(&mut self) {
        *self = Self { text: std::mem::take(&mut self.text), ..Default::default() };
    }

    /// Folders have none of these properties, so they are left out.
    fn by_type(&self) -> bool {
        self.kinds != 0 || self.sizes != 0 || self.times != 0 || self.by_meta()
    }

    /// Depends on what the thumbnail worker finds out about a file.
    fn by_meta(&self) -> bool {
        self.res != 0 || self.tris != 0
    }

    /// The same, with own filters.
    pub fn waits(&self) -> bool {
        self.by_meta() || self.my.iter().any(by_meta)
    }

    pub fn has(&self, id: u64) -> bool {
        self.my.iter().any(|f| f.id == id)
    }

    fn accepts(&self, e: &Entry, (now, today): (i64, i64)) -> bool {
        if !self.by_type() {
            return true;
        }
        let Some(kind) = kind_of(e) else { return false };
        if self.kinds != 0 && self.kinds & 1 << kind == 0 {
            return false;
        }
        if self.sizes != 0 && self.sizes & 1 << [MB, 10 * MB, 100 * MB].partition_point(|&m| m <= e.size) == 0 {
            return false;
        }
        if self.times != 0 {
            let age = now - e.mtime;
            let within = [age <= today, age <= 7 * DAY, age <= 30 * DAY, age <= 365 * DAY, age > 365 * DAY];
            if !within.iter().enumerate().any(|(i, x)| *x && self.times & 1 << i != 0) {
                return false;
            }
        }
        // Resolution speaks about images and triangles about meshes: with both set, either may match.
        !self.by_meta()
            || longest(e).is_some_and(|n| self.res & 1 << [512, 1024, 2048, 4096].partition_point(|&m| m < n) != 0)
            || e.meta.triangles.is_some_and(|n| self.tris & 1 << [1000, 10_000, 100_000].partition_point(|&m| m <= n) != 0)
    }
}

fn longest(e: &Entry) -> Option<u32> {
    Some(e.meta.width?.max(e.meta.height?))
}

/// Lower case, with full-width letters and decomposed kana made equal to their usual forms.
fn fold(s: &str) -> String {
    if s.is_ascii() { s.to_ascii_lowercase() } else { s.nfkc().flat_map(char::to_lowercase).collect() }
}

/// One word to look for. With `*` or `?` in it the whole name has to fit, otherwise it only has to occur.
enum Word {
    Has(String),
    Fits(String),
}

impl Word {
    /// `w` is folded.
    fn new(w: &str) -> Self {
        if w.contains(['*', '?']) { Self::Fits(w.into()) } else { Self::Has(w.into()) }
    }

    fn matches(&self, s: &str) -> bool {
        match self {
            Self::Has(w) => s.contains(w),
            Self::Fits(w) => fits(w, s),
        }
    }
}

/// `*` is for any letters or none, `?` for one. Only the last `*` is ever tried again, so that many of them cost no more
/// than the length of one times that of the other.
fn fits(w: &str, s: &str) -> bool {
    let (w, b) = (w.as_bytes(), s.as_bytes());
    // To the next letter.
    let step = |mut j: usize| {
        j += 1;
        while !s.is_char_boundary(j) {
            j += 1;
        }
        j
    };
    let (mut i, mut j, mut again) = (0, 0, None);
    while j < b.len() {
        match (w.get(i), again) {
            (Some(b'*'), _) => {
                i += 1;
                again = Some((i, j));
            }
            (Some(b'?'), _) => (i, j) = (i + 1, step(j)),
            (Some(c), _) if *c == b[j] => (i, j) = (i + 1, j + 1),
            (_, Some((i2, j2))) => {
                (i, j) = (i2, step(j2));
                again = Some((i, j));
            }
            _ => return false,
        }
    }
    w[i..].iter().all(|c| *c == b'*')
}

/// Words that must all occur. `-word` must not occur; a word with a slash looks at the path.
struct Query(Vec<Part>);

struct Part {
    word: Word,
    path: bool,
    wanted: bool,
}

impl Query {
    fn new(text: &str) -> Self {
        let t = fold(text).replace('\\', "/");
        let word = |w: &str| {
            let (w, wanted) = w.strip_prefix('-').map_or((w, true), |w| (w, false));
            let path = w.contains('/');
            let word = match Word::new(w) {
                // The end of the path has to fit, from the start of a folder's name on.
                Word::Fits(w) if path => Word::Fits(format!("*/{}", w.trim_start_matches('/'))),
                x => x,
            };
            // A lone minus: still typing.
            (!w.is_empty()).then_some(Part { word, path, wanted })
        };
        Self(t.split_whitespace().filter_map(word).collect())
    }

    /// `path` is relative to the searched folder.
    fn matches(&self, path: &str) -> bool {
        if self.0.is_empty() {
            return true;
        }
        let path = fold(path);
        let name = path.rsplit('/').next().unwrap();
        self.0.iter().all(|p| {
            let found = match &p.word {
                Word::Fits(_) if p.path => p.word.matches(&format!("/{path}")),
                w => w.matches(if p.path { &path } else { name }),
            };
            found == p.wanted
        })
    }
}

/// A condition of an own filter, ready to be asked thousands of times.
enum Test {
    Name(Word),
    Kind(u8),
    /// Empty for any tag at all.
    Tag(String),
    Size(u64),
    Time(i64),
    Res(u32),
    Tris(u64),
    Place(Word),
    Texture(Word),
}

pub struct Check {
    any: bool,
    tests: Vec<(Test, bool)>,
}

/// Why a condition cannot be used.
fn test(c: &Cond) -> Result<Test, &'static str> {
    let v = fold(c.value.trim());
    let number = || v.replace(',', "").parse::<f64>().ok().filter(|n| n.is_finite() && *n >= 0.0).ok_or("数字を入れてください");
    Ok(match c.look {
        Look::Name if v.is_empty() => return Err("名前に含む文字を入れてください"),
        Look::Name => Test::Name(Word::new(&v)),
        Look::Place | Look::Texture if v.is_empty() => return Err("文字を入れてください"),
        Look::Place => Test::Place(Word::new(&v.replace('\\', "/"))),
        Look::Texture => Test::Texture(Word::new(&v)),
        Look::Tag => Test::Tag(v),
        Look::Kind => match KIND_IDS.iter().enumerate().filter(|(_, k)| v.split(',').any(|x| x == **k)).fold(0, |m, (i, _)| m | 1 << i) {
            0 => return Err("種類を選んでください"),
            m => Test::Kind(m),
        },
        Look::Size => Test::Size((number()? * MB as f64) as u64),
        Look::Time => Test::Time((number()? * DAY as f64) as i64),
        Look::Res => Test::Res(number()? as u32),
        Look::Tris => Test::Tris(number()? as u64),
    })
}

impl Check {
    pub fn new(f: &MyFilter) -> Result<Self, &'static str> {
        let tests = f.conds.iter().map(|c| Ok((test(c)?, c.other))).collect::<Result<Vec<_>, &str>>()?;
        if tests.is_empty() { Err("条件を1つ以上入れてください") } else { Ok(Self { any: f.any, tests }) }
    }

    /// Files only. What has no resolution or no triangles is neither above nor below a number of them.
    pub fn accepts(&self, e: &Entry, marks: &Marks, now: i64) -> bool {
        let Some(kind) = kind_of(e) else { return false };
        let number = |have: Option<u64>, n: u64, below: bool| have.is_some_and(|h| if below { h <= n } else { h >= n });
        let ok = |(t, other): &(Test, bool)| match t {
            Test::Name(w) => w.matches(&fold(e.name())) != *other,
            Test::Kind(m) => (m & 1 << kind != 0) != *other,
            Test::Tag(w) => marks.tags(&e.rel).any(|t| w.is_empty() || fold(t) == *w) != *other,
            Test::Size(n) => number(Some(e.size), *n, *other),
            Test::Time(n) => (now - e.mtime <= *n) != *other,
            Test::Res(n) => number(longest(e).map(u64::from), *n as u64, *other),
            Test::Tris(n) => number(e.meta.triangles, *n, *other),
            Test::Place(_) | Test::Texture(_) => false,
        };
        if self.any { self.tests.iter().any(ok) } else { self.tests.iter().all(ok) }
    }

    /// The same for a material of Unreal. `texture` is empty for a colour.
    pub fn takes(&self, name: &str, path: &str, texture: &str) -> bool {
        let ok = |(t, other): &(Test, bool)| match t {
            Test::Name(w) => w.matches(&fold(name)) != *other,
            Test::Place(w) => w.matches(&fold(path)) != *other,
            Test::Texture(w) => w.matches(&fold(texture)) != *other,
            _ => false,
        };
        if self.any { self.tests.iter().any(ok) } else { self.tests.iter().all(ok) }
    }
}

/// Everything the filters look at when `dir` is open.
pub fn searched<'a>(all: &'a Entries, dir: &str, scope: Scope) -> Vec<&'a Entry> {
    if scope == Scope::Folder {
        return listing::children(all, dir);
    }
    let prefix = if dir.is_empty() || scope == Scope::Project { String::new() } else { format!("{dir}/") };
    let inside = all.range::<String, _>((Bound::Included(&prefix), Bound::Unbounded));
    inside.take_while(|(r, _)| r.starts_with(&prefix)).map(|(_, e)| e).collect()
}

/// How many files of each of `KINDS` there are to filter.
pub fn count_kinds(v: &[&Entry]) -> [usize; 5] {
    let mut n = [0; 5];
    for k in v.iter().filter_map(|e| kind_of(e)) {
        n[k] += 1;
    }
    n
}

pub fn count_my(v: &[&Entry], marks: &Marks, f: &MyFilter) -> usize {
    let now = clock().0;
    Check::new(f).map_or(0, |c| v.iter().filter(|e| c.accepts(e, marks, now)).count())
}

/// Leaves what passes. `skip` is the length of the part of all paths that was not searched for.
pub fn narrow(v: &mut Vec<&Entry>, marks: &Marks, f: &Filter, skip: usize) {
    if !f.active() {
        return;
    }
    let q = Query::new(&f.text);
    let clock = clock();
    // One that cannot be used lets nothing through, rather than pretending that all of it fits.
    let my: Option<Vec<Check>> = f.my.iter().map(|m| Check::new(m).ok()).collect();
    let Some(my) = my else { return v.clear() };
    v.retain(|e| f.accepts(e, clock) && f.tags.iter().all(|t| marks.has_tag(&e.rel, t)) && my.iter().all(|c| c.accepts(e, marks, clock.0)) && q.matches(&e.rel[skip..]));
}

#[cfg(test)]
pub fn list(all: &Entries, marks: &Marks, dir: &str, f: &Filter, scope: Scope, sort: SortKey, descending: bool) -> Vec<String> {
    let mut v = searched(all, dir, if f.active() { scope } else { Scope::Folder });
    narrow(&mut v, marks, f, if dir.is_empty() || scope == Scope::Project { 0 } else { dir.len() + 1 });
    order(v, sort, descending)
}

/// Folders first, then files, each in the chosen order.
pub fn order(mut v: Vec<&Entry>, sort: SortKey, descending: bool) -> Vec<String> {
    let by = |a: &Entry, b: &Entry| {
        // Files without the property come last in either direction.
        fn known<T: Ord>(a: Option<T>, b: Option<T>, descending: bool) -> Ordering {
            match (a, b) {
                (Some(a), Some(b)) if descending => b.cmp(&a),
                (Some(a), Some(b)) => a.cmp(&b),
                (a, b) => b.is_some().cmp(&a.is_some()),
            }
        }
        let area = |e: &Entry| Some(e.meta.width? as u64 * e.meta.height? as u64);
        match sort {
            SortKey::Name => Ordering::Equal,
            SortKey::Modified => known(Some(a.mtime), Some(b.mtime), descending),
            SortKey::Size => known(Some(a.size), Some(b.size), descending),
            SortKey::Resolution => known(area(a), area(b), descending),
            SortKey::Triangles => known(a.meta.triangles, b.meta.triangles, descending),
            SortKey::Type => known(Some(a.ext()), Some(b.ext()), descending),
        }
    };
    v.sort_by(|a, b| {
        let dirs = (a.kind != Kind::Dir).cmp(&(b.kind != Kind::Dir));
        let names = || natural(a.name(), b.name()).then_with(|| a.rel.cmp(&b.rel));
        dirs.then_with(|| match by(a, b) {
            Ordering::Equal if sort == SortKey::Name && descending => names().reverse(),
            Ordering::Equal => names(),
            o => o,
        })
    });
    v.into_iter().map(|e| e.rel.clone()).collect()
}

#[cfg(test)]
mod tests {
    use super::*;
    use loom_catalog::{Meta, ThumbState};

    fn all() -> Entries {
        use Kind::*;
        let e = |rel: &str, kind, size, width: u32, triangles: u64| {
            let some = |n: u32| (n > 0).then_some(n);
            let meta = Meta { width: some(width), height: some(width / 2), triangles: (triangles > 0).then_some(triangles), ..Default::default() };
            Entry { rel: rel.into(), kind, size, mtime: size as i64, key: 0, thumb: ThumbState::None, meta, added: 0, online: false }
        };
        let v = [
            e("Env", Dir, 0, 0, 0), e("Env/Rock_10.fbx", Mesh, 5, 0, 1000), e("Env/Rock_2.png", Image, 9, 2048, 0),
            e("Env/sub", Dir, 0, 0, 0), e("Env/sub/T_Rock_Normal.exr", Image, 7, 8192, 0), e("Envelope.png", Image, 1, 512, 0),
            e("Env/岩ガケ.png", Image, 3, 1024, 0), e("Env/note.txt", Other, 2, 0, 0), e("Rocks", Dir, 0, 0, 0),
        ];
        v.into_iter().map(|e| (e.rel.clone(), e)).collect()
    }

    fn find(dir: &str, f: Filter, deep: bool) -> Vec<String> {
        list(&all(), &Marks::default(), dir, &f, if deep { Scope::Below } else { Scope::Folder }, SortKey::Name, false)
    }

    fn text(t: &str) -> Filter {
        Filter { text: t.into(), ..Default::default() }
    }

    #[test]
    fn extensions_of_the_filters() {
        assert_eq!(["*.GLB", " .bgeo.SC ", "ＧＬＢ", "a b", "", "..", "a.b.c", "x/y"].map(clean_ext), [Some("glb".into()), Some("bgeo.sc".into()), Some("glb".into()), None, None, None, None, None]);
        let mut own = Exts::new();
        let kind = |own: &Exts, n: &str| kind_in(&table(own), n);
        assert_eq!(["a.FBX", "a.png", "b.hdalc", "c.sbs", "d.glb", "fbx", "x.y.obj", "岩.岩", "a.Bgeo.sc", "a.sc"].map(|n| kind(&own, n)), [0, 1, 2, 3, 4, 4, 0, 4, 0, 4]);
        assert_eq!((give_ext(&mut own, 0, "glb"), give_ext(&mut own, 0, "glb"), give_ext(&mut own, 0, "usd")), (None, Some(0), None));
        assert_eq!(["a.GLB", "a.bgeo.sc", "a.sc", "a.fbx"].map(|n| kind(&own, n)), [0, 0, 4, 0]);
        // It moves, and only what was changed is kept.
        assert_eq!(give_ext(&mut own, 2, "exr"), Some(1));
        assert_eq!((kind(&own, "a.exr"), own.keys().cloned().collect::<Vec<_>>()), (2, vec!["hda".to_string(), "mesh".into(), "texture".into()]));
        first_exts(&mut own, 1);
        assert_eq!((kind(&own, "a.exr"), own.keys().cloned().collect::<Vec<_>>()), (1, vec!["mesh".to_string()]));
        take_ext(&mut own, 1, "png");
        assert_eq!(kind(&own, "a.png"), 4);
        first_exts(&mut own, 0);
        first_exts(&mut own, 1);
        assert!(own.is_empty());
        // Written by hand: a changed list goes before a first one.
        own.insert("sbsar".into(), vec![".FBX".into(), "a b".into()]);
        assert_eq!((kind(&own, "a.fbx"), kind(&own, "a.sbs"), exts_of(&own)[0].clone()), (3, 4, ["obj", "bgeo", "bgeo.sc", "geo"].map(String::from).to_vec()));
    }

    #[test]
    fn text_search() {
        assert_eq!(find("", text("rock"), true), ["Rocks", "Env/Rock_2.png", "Env/Rock_10.fbx", "Env/sub/T_Rock_Normal.exr"]);
        assert_eq!(find("Env", text("ROCK"), false), ["Env/Rock_2.png", "Env/Rock_10.fbx"]);
        assert_eq!(find("", text("rock -normal .png"), true), ["Env/Rock_2.png"]);
        assert_eq!(find("", text("sub\\ rock"), true), ["Env/sub/T_Rock_Normal.exr"]);
        // The searched folder itself is not part of the path.
        assert!(find("Env", text("env/"), true).is_empty());
        // Full-width letters, half-width kana, and an unfinished exclusion.
        assert_eq!(find("", text("Ｒｏｃｋ＿２ -"), true), ["Env/Rock_2.png"]);
        assert_eq!(find("", text("ｶﾞｹ"), true), ["Env/岩ガケ.png"]);
        assert_eq!(find("", text("  "), true), ["Env", "Rocks", "Envelope.png"]);
    }

    #[test]
    fn wildcards() {
        let yes = [("*.fbx", "a.fbx"), ("*", ""), ("*", "岩"), ("a*", "a"), ("t_*_n.png", "t_rock_n.png"), ("t_*_n.png", "t_a_n_n.png"), ("??", "岩壁"), ("*?a", "岩a"), ("*??", "岩壁"), ("a**b", "ab"), ("*a*b*", "xxaxxbxx"), ("*岩?.png", "大岩壁.png")];
        let no = [("*.fbx", "a.fbx.bak"), ("*.fbx", "a.fb"), ("t_*_n.png", "t_n.png"), ("t_*_n.png", "xt_a_n.png"), ("?", ""), ("?", "岩壁"), ("*??", "岩"), ("*??a", "岩a"), ("a*b", "abc"), ("a?c", "ac")];
        assert_eq!(yes.iter().filter(|(w, s)| !fits(w, s)).collect::<Vec<_>>(), Vec::<&(&str, &str)>::new());
        assert_eq!(no.iter().filter(|(w, s)| fits(w, s)).collect::<Vec<_>>(), Vec::<&(&str, &str)>::new());
        assert_eq!(find("", text("*.FBX"), true), ["Env/Rock_10.fbx"]);
        // The whole name with its extension, which a word without them does not ask for.
        assert_eq!((find("", text("rock_*"), true), find("", text("rock_?.png"), true)), (vec!["Env/Rock_2.png".to_string(), "Env/Rock_10.fbx".into()], vec!["Env/Rock_2.png".to_string()]));
        assert_eq!(find("", text("rock -*.png -*.exr"), true), ["Rocks", "Env/Rock_10.fbx"]);
        // Full-width signs and letters, and half-width kana.
        assert_eq!(find("", text("＊ｶﾞｹ．ＰＮＧ"), true), ["Env/岩ガケ.png"]);
        assert_eq!(find("", text("？ガケ.*"), true), ["Env/岩ガケ.png"]);
        // Paths: from any folder on, through any number of them.
        assert_eq!(find("", text("env/*.png"), true), ["Env/Rock_2.png", "Env/岩ガケ.png"]);
        assert_eq!(find("", text("sub\\t_*.exr"), true), ["Env/sub/T_Rock_Normal.exr"]);
        assert_eq!(find("", text("env/*normal.exr"), true), ["Env/sub/T_Rock_Normal.exr"]);
        assert_eq!(find("", text("*.png -env/*"), true), ["Envelope.png"]);
        assert!(find("", text("nv/*.png"), true).is_empty());
        let my = |value: &str, other| {
            let my = MyFilter { id: 1, conds: vec![Cond { look: Look::Name, other, value: value.into() }], ..Default::default() };
            find("", Filter { my: vec![my], ..Default::default() }, true)
        };
        assert_eq!((my("Rock_?.*", false), my("*.png", true).len()), (vec!["Env/Rock_2.png".to_string()], 3));
        // Many stars in one word, against long names that almost fit.
        let (w, s) = ("*a".repeat(40) + "b", "a".repeat(250));
        let t = std::time::Instant::now();
        assert!((0..20_000).all(|_| !fits(&w, &s)));
        println!("20,000 names, 40 stars: {:?}", t.elapsed());
    }

    #[test]
    fn filters() {
        let f = Filter { kinds: 1, ..Default::default() };
        assert_eq!(find("", f, true), ["Env/Rock_10.fbx"]);
        let f = Filter { res: 0b10101, ..Default::default() };
        assert_eq!(find("", f.clone(), true), ["Envelope.png", "Env/Rock_2.png", "Env/sub/T_Rock_Normal.exr"]);
        assert_eq!(find("", f, false), ["Envelope.png"]);
        let f = Filter { res: 0b00010, tris: 0b0010, ..Default::default() };
        assert_eq!(find("Env", f.clone(), true), ["Env/Rock_10.fbx", "Env/岩ガケ.png"]);
        assert_eq!(find("Env", Filter { kinds: 2, ..f }, true), ["Env/岩ガケ.png"]);
    }

    #[test]
    fn whole_project_from_any_folder() {
        let find = |f: Filter| list(&all(), &Marks::default(), "Env/sub", &f, Scope::Project, SortKey::Name, false);
        assert_eq!(find(text("envelope")), ["Envelope.png"]);
        assert_eq!(find(text("env/ rock -normal")), ["Env/Rock_2.png", "Env/Rock_10.fbx"]);
        assert_eq!(find(Filter::default()), ["Env/sub/T_Rock_Normal.exr"]); // nothing to search for: the folder
        assert_eq!(count_kinds(&searched(&all(), "Env/sub", Scope::Project)), [1, 4, 0, 0, 1]);
        assert_eq!(count_kinds(&searched(&all(), "Env", Scope::Folder)), [1, 2, 0, 0, 1]);
    }

    #[test]
    fn sizes_times_and_houdini_files() {
        let (now, today) = (1000 * DAY, DAY / 2);
        let e = |rel: &str, size, age| Entry { rel: rel.into(), kind: Kind::Other, size, mtime: now - age, key: 0, thumb: ThumbState::None, meta: Meta::default(), added: 0, online: false };
        let ok = |f: &Filter, e: &Entry| f.accepts(e, (now, today));
        let size = |i: u8| Filter { sizes: 1 << i, ..Default::default() };
        assert!(ok(&size(0), &e("a", MB - 1, 0)) && !ok(&size(0), &e("a", MB, 0)) && ok(&size(1), &e("a", MB, 0)) && ok(&size(3), &e("a", 100 * MB, 0)));
        let time = |m: u8| Filter { times: m, ..Default::default() };
        assert!(ok(&time(1), &e("a", 0, today)) && !ok(&time(1), &e("a", 0, today + 1)) && ok(&time(0b11), &e("a", 0, 7 * DAY)) && !ok(&time(0b11), &e("a", 0, 8 * DAY)));
        assert!(ok(&time(0b10000), &e("a", 0, 400 * DAY)) && !ok(&time(0b1000), &e("a", 0, 400 * DAY)));
        // A clock that is ahead elsewhere on the network: still today.
        assert!(ok(&time(1), &e("a", 0, -DAY)));
        assert_eq!(["a.HDA", "b.sbs", "c.sbsar", "d.txt"].map(|n| kind_of(&e(n, 0, 0)).unwrap()), [2, 3, 3, 4]);
        let mut f = Filter { text: "x".into(), kinds: 0b11, sizes: 1, ..Default::default() };
        assert_eq!(f.count(), 3);
        f.clear();
        assert_eq!(f, text("x"));
    }

    #[test]
    fn own_filters() {
        let c = |look, other, value: &str| Cond { look, other, value: value.into() };
        let run = |any, conds: Vec<Cond>, more: Filter| {
            let my = MyFilter { id: 1, any, conds, ..Default::default() };
            find("", Filter { my: vec![my], ..more }, true)
        };
        let none = Filter::default;
        assert_eq!(run(false, vec![c(Look::Res, false, "２０４８")], none()), ["Env/Rock_2.png", "Env/sub/T_Rock_Normal.exr"]);
        assert_eq!(run(false, vec![c(Look::Res, true, "1,024")], none()), ["Envelope.png", "Env/岩ガケ.png"]);
        assert_eq!(run(false, vec![c(Look::Res, false, "2048"), c(Look::Name, true, "normal")], none()), ["Env/Rock_2.png"]);
        assert_eq!(run(true, vec![c(Look::Kind, false, "mesh,other"), c(Look::Name, false, "ガケ")], none()), ["Env/note.txt", "Env/Rock_10.fbx", "Env/岩ガケ.png"]);
        assert_eq!(run(false, vec![c(Look::Kind, true, "texture")], none()), ["Env/note.txt", "Env/Rock_10.fbx"]);
        assert_eq!(run(false, vec![c(Look::Tris, false, "1000")], none()), ["Env/Rock_10.fbx"]);
        assert_eq!(run(false, vec![c(Look::Tag, true, "")], none()).len(), 6);
        assert!(run(false, vec![c(Look::Tag, false, "")], none()).is_empty() && run(false, vec![c(Look::Time, false, "1")], none()).is_empty());
        // Kinds among themselves are alternatives; an own filter narrows them further.
        assert_eq!(run(false, vec![c(Look::Name, false, "rock")], Filter { kinds: 0b11, ..none() }).len(), 3);
        assert_eq!(run(false, vec![c(Look::Name, false, "rock")], Filter { kinds: 0b1, ..none() }), ["Env/Rock_10.fbx"]);
        assert!(run(false, vec![c(Look::Size, false, "x")], none()).is_empty());
        for bad in [c(Look::Size, false, ""), c(Look::Name, false, " "), c(Look::Kind, false, "x"), c(Look::Res, false, "-1")] {
            assert!(Check::new(&MyFilter { conds: vec![bad], ..Default::default() }).is_err());
        }
        assert!(Check::new(&MyFilter::default()).is_err());
        let f = Filter { text: "x".into(), kinds: 1, ..none() };
        assert_eq!(serde_json::from_value::<Filter>(serde_json::to_value(&f).unwrap()).unwrap(), f);
    }

    #[test]
    fn sorting() {
        let f = Filter::default();
        let by = |k, d| list(&all(), &Marks::default(), "Env", &f, Scope::Folder, k, d).into_iter().map(|r| r[4..].to_string()).collect::<Vec<_>>();
        assert_eq!(by(SortKey::Name, true), ["sub", "岩ガケ.png", "Rock_10.fbx", "Rock_2.png", "note.txt"]);
        assert_eq!(by(SortKey::Size, true), ["sub", "Rock_2.png", "Rock_10.fbx", "岩ガケ.png", "note.txt"]);
        assert_eq!(by(SortKey::Resolution, false), ["sub", "岩ガケ.png", "Rock_2.png", "note.txt", "Rock_10.fbx"]);
        assert_eq!(by(SortKey::Resolution, true)[1..3], ["Rock_2.png", "岩ガケ.png"]);
        assert_eq!(by(SortKey::Type, false), ["sub", "Rock_10.fbx", "Rock_2.png", "岩ガケ.png", "note.txt"]);
    }
}
