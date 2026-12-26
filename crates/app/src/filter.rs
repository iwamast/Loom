//! Searching, filtering and sorting the catalog.
use crate::listing::{self, Entries, natural};
use clio_catalog::{Entry, Kind, Marks, Scope, SortKey};
use std::cmp::Ordering;
use std::collections::BTreeSet;
use std::ops::Bound;
use unicode_normalization::UnicodeNormalization;

/// Longest side of an image, in pixels.
pub const RES: [&str; 5] = ["〜512", "1K（513〜1024）", "2K（1025〜2048）", "4K（2049〜4096）", "4K 超（8K など）"];
/// Triangles of a mesh.
pub const TRIS: [&str; 4] = ["〜1,000", "1,000〜1 万", "1 万〜10 万", "10 万〜"];
pub const KINDS: [&str; 5] = ["メッシュ", "テクスチャ", "HDA", "SBSAR", "その他"];
pub const SIZES: [&str; 4] = ["〜1 MB", "1〜10 MB", "10〜100 MB", "100 MB〜"];
/// Counted back from now; choosing two means the longer one.
pub const TIMES: [&str; 5] = ["今日", "7 日以内", "30 日以内", "1 年以内", "1 年より前"];
const MB: u64 = 1 << 20;
/// File times count in steps of 100 ns.
const DAY: i64 = 86_400 * 10_000_000;

/// Which of `KINDS` a file is; none for folders.
pub fn kind_of(e: &Entry) -> Option<usize> {
    Some(match e.kind {
        Kind::Dir => return None,
        Kind::Mesh => 0,
        Kind::Image => 1,
        Kind::Other => {
            let is = |v: &[&str]| v.iter().any(|x| e.ext().eq_ignore_ascii_case(x));
            if is(&["hda", "hdanc", "hdalc", "otl"]) { 2 } else if is(&["sbsar", "sbs"]) { 3 } else { 4 }
        }
    })
}

/// Now, and how much of today is over.
fn clock() -> (i64, i64) {
    let now = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map_or(0, |d| (d.as_nanos() / 100) as i64);
    let t = unsafe { windows::Win32::System::SystemInformation::GetLocalTime() };
    (now, (t.wHour as i64 * 3600 + t.wMinute as i64 * 60 + t.wSecond as i64) * 10_000_000)
}

/// What to show. In the masks a bit stands for one choice; none set means no restriction.
#[derive(Clone, Default, PartialEq, Debug)]
pub struct Filter {
    pub text: String,
    pub kinds: u8,
    pub res: u8,
    pub tris: u8,
    pub sizes: u8,
    pub times: u8,
    /// All of these must be there.
    pub tags: BTreeSet<String>,
}

impl Filter {
    pub fn active(&self) -> bool {
        !self.text.trim().is_empty() || !self.tags.is_empty() || self.by_type()
    }

    /// How many filters are on besides the text.
    pub fn count(&self) -> usize {
        self.kinds.count_ones() as usize + self.tags.len() + [self.res, self.tris, self.sizes, self.times].iter().filter(|x| **x != 0).count()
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
    pub fn by_meta(&self) -> bool {
        self.res != 0 || self.tris != 0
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

/// Words that must all occur. `-word` must not occur; a word with a slash looks at the path.
struct Query(Vec<(String, bool)>);

impl Query {
    fn new(text: &str) -> Self {
        let t = fold(text).replace('\\', "/");
        let word = |w: &str| match w.strip_prefix('-') {
            Some("") => None, // a lone minus: still typing
            Some(w) => Some((w.to_string(), false)),
            None => Some((w.to_string(), true)),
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
        self.0.iter().all(|(w, wanted)| if w.contains('/') { path.contains(w) } else { name.contains(w) } == *wanted)
    }
}

/// Everything the filters look at when `dir` is open.
fn searched<'a>(all: &'a Entries, dir: &str, scope: Scope) -> Vec<&'a Entry> {
    if scope == Scope::Folder {
        return listing::children(all, dir);
    }
    let prefix = if dir.is_empty() || scope == Scope::Project { String::new() } else { format!("{dir}/") };
    let inside = all.range::<String, _>((Bound::Included(&prefix), Bound::Unbounded));
    inside.take_while(|(r, _)| r.starts_with(&prefix)).map(|(_, e)| e).collect()
}

/// How many files of each of `KINDS` there are to filter.
pub fn count_kinds(all: &Entries, dir: &str, scope: Scope) -> [usize; 5] {
    let mut n = [0; 5];
    for k in searched(all, dir, scope).into_iter().filter_map(kind_of) {
        n[k] += 1;
    }
    n
}

/// The items to show for `dir`: folders first, then files, each in the chosen order.
pub fn list(all: &Entries, marks: &Marks, dir: &str, f: &Filter, scope: Scope, sort: SortKey, descending: bool) -> Vec<String> {
    let mut v = searched(all, dir, if f.active() { scope } else { Scope::Folder });
    if f.active() {
        let q = Query::new(&f.text);
        let skip = if dir.is_empty() || scope == Scope::Project { 0 } else { dir.len() + 1 };
        let clock = clock();
        v.retain(|e| f.accepts(e, clock) && f.tags.iter().all(|t| marks.has_tag(&e.rel, t)) && q.matches(&e.rel[skip..]));
    }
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
    use clio_catalog::{Meta, ThumbState};

    fn all() -> Entries {
        use Kind::*;
        let e = |rel: &str, kind, size, width: u32, triangles: u64| {
            let some = |n: u32| (n > 0).then_some(n);
            let meta = Meta { width: some(width), height: some(width / 2), triangles: (triangles > 0).then_some(triangles), ..Default::default() };
            Entry { rel: rel.into(), kind, size, mtime: size as i64, key: 0, thumb: ThumbState::None, meta }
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
        assert_eq!(count_kinds(&all(), "Env/sub", Scope::Project), [1, 4, 0, 0, 1]);
        assert_eq!(count_kinds(&all(), "Env", Scope::Folder), [1, 2, 0, 0, 1]);
    }

    #[test]
    fn sizes_times_and_houdini_files() {
        let (now, today) = (1000 * DAY, DAY / 2);
        let e = |rel: &str, size, age| Entry { rel: rel.into(), kind: Kind::Other, size, mtime: now - age, key: 0, thumb: ThumbState::None, meta: Meta::default() };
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
