//! Turning the flat catalog into what the panes show.
use loom_catalog::{Entry, Kind};
use std::cmp::Ordering;
use std::collections::{BTreeMap, HashMap, HashSet};
use std::ops::Bound;

pub type Entries = BTreeMap<String, Entry>;

pub struct TreeRow {
    pub rel: String,
    pub depth: usize,
    pub has_children: bool,
    pub open: bool,
}

/// Direct children of `dir`, skipping over the contents of sub-folders.
pub fn children<'a>(all: &'a Entries, dir: &str) -> Vec<&'a Entry> {
    let prefix = if dir.is_empty() { String::new() } else { format!("{dir}/") };
    let from = |b: String| all.range::<String, _>((Bound::Included(b), Bound::Unbounded));
    let (mut rest, mut out) = (from(prefix.clone()), vec![]);
    while let Some((rel, e)) = rest.next() {
        let Some(tail) = rel.strip_prefix(&prefix) else { break };
        match tail.find('/') {
            // '0' is the character after '/': jumps past everything inside this sub-folder.
            Some(i) => rest = from(format!("{prefix}{}0", &tail[..i])),
            None => out.push(e),
        }
    }
    out
}

/// Case-insensitive, with numbers compared by value: `a2` before `a10`.
pub fn natural(a: &str, b: &str) -> Ordering {
    /// The number at the start without leading zeros, and what comes after it.
    fn number(s: &str) -> (&str, &str) {
        let (n, rest) = s.split_at(s.find(|c: char| !c.is_ascii_digit()).unwrap_or(s.len()));
        (n.trim_start_matches('0'), rest)
    }
    // Called hundreds of thousands of times to sort a large project: nothing is allocated.
    let (mut x, mut y) = (a, b);
    loop {
        let (Some(c), Some(d)) = (x.chars().next(), y.chars().next()) else {
            return x.len().min(1).cmp(&y.len().min(1)).then(a.cmp(b));
        };
        let o = if c.is_ascii_digit() && d.is_ascii_digit() {
            let ((m, after_m), (n, after_n)) = (number(x), number(y));
            (x, y) = (after_m, after_n);
            m.len().cmp(&n.len()).then_with(|| m.cmp(n))
        } else {
            (x, y) = (&x[c.len_utf8()..], &y[d.len_utf8()..]);
            if c == d {
                Ordering::Equal
            } else if c.is_ascii() && d.is_ascii() {
                c.to_ascii_lowercase().cmp(&d.to_ascii_lowercase())
            } else {
                c.to_lowercase().cmp(d.to_lowercase())
            }
        };
        if o != Ordering::Equal {
            return o;
        }
    }
}

/// `order`: folders that were put in their place by hand; the others follow by name.
pub fn tree(all: &Entries, expanded: &HashSet<String>, order: &HashMap<&str, usize>) -> Vec<TreeRow> {
    let mut out = vec![];
    walk(all, "", 0, expanded, &|_| true, order, &mut out);
    out
}

/// The tree below a folder outside of the project. `known`: folders that have been read.
pub fn branch(all: &Entries, dir: &str, expanded: &HashSet<String>, known: &dyn Fn(&str) -> bool) -> Vec<TreeRow> {
    let mut out = vec![];
    walk(all, dir, 0, expanded, known, &HashMap::new(), &mut out);
    out
}

fn walk(all: &Entries, dir: &str, depth: usize, expanded: &HashSet<String>, known: &dyn Fn(&str) -> bool, order: &HashMap<&str, usize>, out: &mut Vec<TreeRow>) {
    let mut subs: Vec<_> = children(all, dir).into_iter().filter(|e| e.kind == Kind::Dir).collect();
    let open = dir.is_empty() || expanded.contains(dir);
    out.push(TreeRow { rel: dir.to_string(), depth, has_children: !subs.is_empty() || !known(dir), open });
    if open {
        let place = |e: &Entry| order.get(e.rel.as_str()).copied().unwrap_or(usize::MAX);
        subs.sort_by(|a, b| place(a).cmp(&place(b)).then_with(|| natural(a.name(), b.name())));
        for s in subs {
            walk(all, &s.rel, depth + 1, expanded, known, order, out);
        }
    }
}

pub fn file_size(b: u64) -> String {
    match b {
        0..1024 => format!("{b} B"),
        1024..1_048_576 => format!("{:.1} KB", b as f64 / 1024.0),
        1_048_576..1_073_741_824 => format!("{:.1} MB", b as f64 / 1_048_576.0),
        _ => format!("{:.2} GB", b as f64 / 1_073_741_824.0),
    }
}

/// Puts what belongs there in the place of each `{}`. People change these texts: ones without a place are fine, too.
pub fn fill(text: &str, with: &[&dyn std::fmt::Display]) -> String {
    let mut parts = text.split("{}");
    let mut out = parts.next().unwrap_or_default().to_string();
    let mut with = with.iter();
    for p in parts {
        out += &with.next().map_or(String::new(), |w| w.to_string());
        out += p;
    }
    out
}

pub fn thousands(n: u64) -> String {
    let s = n.to_string();
    let mut out = String::new();
    for (i, c) in s.chars().enumerate() {
        if i > 0 && (s.len() - i) % 3 == 0 {
            out.push(',');
        }
        out.push(c);
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;
    use loom_catalog::{Meta, ThumbState};

    fn all(rels: &[(&str, Kind)]) -> Entries {
        let e = |r: &str, kind| Entry {
            rel: r.into(), kind, size: 0, mtime: 0, key: 0, thumb: ThumbState::None, meta: Meta::default(), added: 0, online: false,
        };
        rels.iter().map(|(r, k)| (r.to_string(), e(r, *k))).collect()
    }

    #[test]
    fn lists_only_direct_children_in_order() {
        use Kind::*;
        // "a b" and "a-b" sort between "a" and "a/..." in the map.
        let m = all(&[
            ("a", Dir), ("a b", Dir), ("a b/x", Other), ("a-b", Other), ("a/f10", Other), ("a/F2", Other),
            ("a/sub", Dir), ("a/sub/deep", Dir), ("a/sub/deep/z", Other), ("b", Other),
        ]);
        let folder = |dir| crate::filter::list(&m, &Default::default(), dir, &Default::default(), loom_catalog::Scope::Below, Default::default(), false);
        assert_eq!(folder(""), ["a", "a b", "a-b", "b"]);
        assert_eq!(folder("a"), ["a/sub", "a/F2", "a/f10"]);
        assert_eq!(folder("a/sub/deep"), ["a/sub/deep/z"]);
        let open: HashSet<String> = ["a".to_string()].into();
        let t: Vec<_> = tree(&m, &open, &HashMap::new()).into_iter().map(|r| (r.rel, r.depth, r.has_children)).collect();
        let want = [("", 0, true), ("a", 1, true), ("a/sub", 2, true), ("a b", 1, false)];
        assert_eq!(t, want.map(|(r, d, c)| (r.to_string(), d, c)));
    }

    #[test]
    fn formats() {
        assert_eq!(thousands(1234567), "1,234,567");
        assert_eq!(file_size(1536), "1.5 KB");
        assert_eq!(natural("T_07_a", "T_7_b"), Ordering::Less);
        for (a, b, want) in [("a", "a1", Ordering::Less), ("a7", "a07", Ordering::Greater), ("A7", "a07", Ordering::Less), ("a", "a", Ordering::Equal), ("岩10", "岩9x", Ordering::Greater), ("Éa", "éb", Ordering::Less), ("a_", "a1", Ordering::Greater), ("0", "00", Ordering::Less)] {
            assert_eq!((natural(a, b), natural(b, a)), (want, want.reverse()), "{a} {b}");
        }
    }
}
