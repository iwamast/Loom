//! Turning the flat catalog into what the panes show.
use clio_catalog::{Entry, Kind};
use std::cmp::Ordering;
use std::collections::{BTreeMap, HashSet};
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
    let mut from = Bound::Included(prefix.clone());
    let mut out = vec![];
    while let Some((rel, e)) = all.range::<String, _>((from.clone(), Bound::Unbounded)).next() {
        let Some(tail) = rel.strip_prefix(&prefix) else { break };
        from = match tail.find('/') {
            // '0' is the character after '/': jumps past everything inside this sub-folder.
            Some(i) => Bound::Included(format!("{prefix}{}0", &tail[..i])),
            None => {
                out.push(e);
                Bound::Excluded(rel.clone())
            }
        };
    }
    out
}

/// Case-insensitive, with numbers compared by value: `a2` before `a10`.
pub fn natural(a: &str, b: &str) -> Ordering {
    let (mut x, mut y) = (a.chars().peekable(), b.chars().peekable());
    loop {
        match (x.peek().copied(), y.peek().copied()) {
            (None, None) => return a.cmp(b),
            (None, _) => return Ordering::Less,
            (_, None) => return Ordering::Greater,
            (Some(c), Some(d)) if c.is_ascii_digit() && d.is_ascii_digit() => {
                let num = |it: &mut std::iter::Peekable<std::str::Chars>| {
                    let mut s = String::new();
                    while let Some(c) = it.next_if(char::is_ascii_digit) {
                        s.push(c);
                    }
                    s.trim_start_matches('0').to_string()
                };
                let (m, n) = (num(&mut x), num(&mut y));
                let o = m.len().cmp(&n.len()).then(m.cmp(&n));
                if o != Ordering::Equal {
                    return o;
                }
            }
            (Some(c), Some(d)) => {
                let o = c.to_lowercase().cmp(d.to_lowercase());
                if o != Ordering::Equal {
                    return o;
                }
                x.next();
                y.next();
            }
        }
    }
}

/// Folders first, then files, each in natural order.
pub fn folder(all: &Entries, dir: &str) -> Vec<String> {
    let mut v = children(all, dir);
    v.sort_by(|a, b| (a.kind != Kind::Dir).cmp(&(b.kind != Kind::Dir)).then_with(|| natural(a.name(), b.name())));
    v.into_iter().map(|e| e.rel.clone()).collect()
}

pub fn tree(all: &Entries, expanded: &HashSet<String>) -> Vec<TreeRow> {
    fn walk(all: &Entries, dir: &str, depth: usize, expanded: &HashSet<String>, out: &mut Vec<TreeRow>) {
        let mut subs: Vec<_> = children(all, dir).into_iter().filter(|e| e.kind == Kind::Dir).collect();
        let open = dir.is_empty() || expanded.contains(dir);
        out.push(TreeRow { rel: dir.to_string(), depth, has_children: !subs.is_empty(), open });
        if open {
            subs.sort_by(|a, b| natural(a.name(), b.name()));
            for s in subs {
                walk(all, &s.rel, depth + 1, expanded, out);
            }
        }
    }
    let mut out = vec![];
    walk(all, "", 0, expanded, &mut out);
    out
}

pub fn file_size(b: u64) -> String {
    match b {
        0..1024 => format!("{b} B"),
        1024..1_048_576 => format!("{:.1} KB", b as f64 / 1024.0),
        1_048_576..1_073_741_824 => format!("{:.1} MB", b as f64 / 1_048_576.0),
        _ => format!("{:.2} GB", b as f64 / 1_073_741_824.0),
    }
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
    use clio_catalog::{Meta, ThumbState};

    fn all(rels: &[(&str, Kind)]) -> Entries {
        let e = |r: &str, kind| Entry {
            rel: r.into(), kind, size: 0, mtime: 0, key: 0, thumb: ThumbState::None, meta: Meta::default(),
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
        assert_eq!(folder(&m, ""), ["a", "a b", "a-b", "b"]);
        assert_eq!(folder(&m, "a"), ["a/sub", "a/F2", "a/f10"]);
        assert_eq!(folder(&m, "a/sub/deep"), ["a/sub/deep/z"]);
        let open: HashSet<String> = ["a".to_string()].into();
        let t: Vec<_> = tree(&m, &open).into_iter().map(|r| (r.rel, r.depth, r.has_children)).collect();
        let want = [("", 0, true), ("a", 1, true), ("a/sub", 2, true), ("a b", 1, false)];
        assert_eq!(t, want.map(|(r, d, c)| (r.to_string(), d, c)));
    }

    #[test]
    fn formats() {
        assert_eq!(thousands(1234567), "1,234,567");
        assert_eq!(file_size(1536), "1.5 KB");
        assert_eq!(natural("T_07_a", "T_7_b"), Ordering::Less);
    }
}
