//! A text file that says what is left out, written like a `.gitignore`. Upper and lower case are the same, as they are to
//! Windows.
use std::path::{Path, PathBuf};
use std::time::SystemTime;

struct Rule {
    /// This one is not left out after all.
    not: bool,
    /// Only folders.
    dir: bool,
    parts: Vec<String>,
}

type Stamp = Option<(Option<SystemTime>, u64)>;

fn stamp(p: &Path) -> Stamp {
    std::fs::metadata(p).ok().map(|m| (m.modified().ok(), m.len()))
}

#[derive(Default)]
pub(crate) struct List {
    file: Option<PathBuf>,
    read: Stamp,
    rules: Vec<Rule>,
    /// The rules begin at the folder of the file: this comes before the paths of the project, or is taken from them.
    above: String,
    below: String,
}

fn slashed(p: &Path) -> String {
    p.to_string_lossy().replace('\\', "/").to_lowercase()
}

impl List {
    /// `root`: of the project. A file that lies somewhere else speaks as if it were there.
    pub fn new(file: Option<&Path>, root: &Path) -> Self {
        let Some(file) = file else { return Self::default() };
        let read = stamp(file);
        let text = std::fs::read(file).map(|b| String::from_utf8_lossy(&b).into_owned()).unwrap_or_default();
        let (root, dir) = (slashed(root), file.parent().map(slashed).unwrap_or_default());
        let after = |a: &str, b: &str| a.strip_prefix(b.trim_end_matches('/')).and_then(|r| r.strip_prefix('/')).map(|r| format!("{}/", r.trim_end_matches('/'))).unwrap_or_default();
        Self { file: Some(file.into()), read, rules: text.trim_start_matches('\u{feff}').lines().filter_map(rule).collect(), above: after(&root, &dir), below: after(&dir, &root) }
    }

    /// It was written since it was read, or came or went.
    pub fn stale(&self) -> bool {
        self.file.as_ref().is_some_and(|f| stamp(f) != self.read)
    }

    /// `rel`: from the root, in small letters. What a folder is left out for holds for all that is in it, but that is
    /// for others to ask. `dir` is only asked if it matters.
    pub fn hits(&self, rel: &str, dir: impl Fn() -> bool) -> bool {
        if self.rules.is_empty() {
            return false;
        }
        let Some(rel) = rel.strip_prefix(&self.below) else { return false };
        let path = format!("{}{rel}", self.above);
        let r: Vec<&str> = path.split('/').collect();
        self.rules.iter().rev().find(|x| go(&x.parts, &r) && (!x.dir || dir())).is_some_and(|x| !x.not)
    }
}

fn rule(line: &str) -> Option<Rule> {
    // Spaces at the end do not count, unless a \ is before them.
    let mut l = line.trim_end_matches(['\r', '\n']);
    while l.ends_with([' ', '\t']) && !l.ends_with("\\ ") {
        l = &l[..l.len() - 1];
    }
    if l.is_empty() || l.starts_with('#') {
        return None;
    }
    let (not, l) = l.strip_prefix('!').map_or((false, l), |l| (true, l));
    let (dir, l) = l.strip_suffix('/').map_or((false, l), |l| (true, l));
    // With a / before its end it is meant from where the file is, else for any folder.
    let bound = l.contains('/');
    let l = l.strip_prefix('/').unwrap_or(l).to_lowercase();
    if l.is_empty() {
        return None;
    }
    let mut parts: Vec<String> = if bound { vec![] } else { vec!["**".into()] };
    parts.extend(l.split('/').map(String::from));
    Some(Rule { not, dir, parts })
}

fn go(p: &[String], r: &[&str]) -> bool {
    match (p.split_first(), r.split_first()) {
        // At the end it stands for what is in the folder, and not for the folder itself.
        (Some((a, [])), _) if a == "**" => !r.is_empty(),
        (Some((a, rest)), _) if a == "**" => go(rest, r) || r.split_first().is_some_and(|(_, r)| go(p, r)),
        (Some((a, p)), Some((b, r))) => glob(&a.chars().collect::<Vec<_>>(), &b.chars().collect::<Vec<_>>()) && go(p, r),
        (a, b) => a.is_none() && b.is_none(),
    }
}

/// One step of a pattern: how long it is, and whether it takes the letter.
fn one(p: &[char], c: char) -> (usize, bool) {
    match p[0] {
        '?' => (1, true),
        '\\' if p.len() > 1 => (2, p[1] == c),
        '[' => {
            let not = matches!(p.get(1), Some('!' | '^'));
            let from = 1 + not as usize;
            // A ] right at the beginning is one of the letters.
            let Some(end) = p.iter().enumerate().skip(from + 1).find(|x| *x.1 == ']').map(|x| x.0) else { return (1, c == '[') };
            let (mut i, mut yes) = (from, false);
            while i < end {
                if i + 2 < end && p[i + 1] == '-' {
                    yes |= p[i] <= c && c <= p[i + 2];
                    i += 3;
                } else {
                    yes |= p[i] == c;
                    i += 1;
                }
            }
            (end + 1, yes != not)
        }
        x => (1, x == c),
    }
}

fn glob(p: &[char], n: &[char]) -> bool {
    // Where to go on when the last `*` has to stand for one letter more.
    let (mut i, mut j, mut again) = (0, 0, None);
    while j < n.len() {
        if p.get(i) == Some(&'*') {
            i += 1;
            again = Some((i, j));
            continue;
        }
        if i < p.len() {
            let (long, yes) = one(&p[i..], n[j]);
            if yes {
                (i, j) = (i + long, j + 1);
                continue;
            }
        }
        let Some((a, b)) = again else { return false };
        again = Some((a, b + 1));
        (i, j) = (a, b + 1);
    }
    p[i..].iter().all(|c| *c == '*')
}

#[cfg(test)]
mod tests {
    use super::*;

    fn list(text: &str) -> List {
        List { rules: text.lines().filter_map(rule).collect(), ..Default::default() }
    }

    #[test]
    fn as_git_reads_it() {
        // Each is a file, or a folder if it ends with a /.
        let of = |text: &str, v: &[&str]| {
            let l = list(text);
            v.iter().map(|p| l.hits(p.trim_end_matches('/'), || p.ends_with('/'))).collect::<Vec<_>>()
        };
        assert_eq!(of("# note\n\n*.tmp  \n\\#a\n", &["a.tmp", "x/b.tmp", "a.tmpx", "#a", "note"]), [true, true, false, true, false]);
        assert_eq!(of("Saved/", &["saved/", "x/saved/", "saved", "savedx/"]), [true, true, false, false]);
        assert_eq!(of("/saved\nenv/old", &["saved/", "x/saved", "env/old", "x/env/old"]), [true, false, true, false]);
        assert_eq!(of("*.png\n!keep*.png\nkeep_not.png", &["a.png", "keep1.png", "keep_not.png"]), [true, false, true]);
        assert_eq!(of("a/**/z\nb/**\n**/c/d", &["a/z", "a/1/2/z", "b/", "b/x", "x/y/c/d", "c/d"]), [true, true, false, true, true, true]);
        assert_eq!(of("v[0-9][!a]\n[x\n[]]q\na\\*", &["v1b", "v1a", "vxb", "[x", "]q", "a*", "ab"]), [true, false, false, true, true, true, false]);
        assert_eq!(of("*a*b?", &["xxaxbbc", "xab", "abc"]), [true, false, true]);
        assert_eq!(of("*\n!*/\n!*.fbx", &["a.png", "d/", "d/m.fbx"]), [true, false, false]);
    }

    #[test]
    fn from_where_the_file_is() {
        let d = std::env::temp_dir().join(format!("loom-ignore-{}", std::process::id()));
        let root = d.join("Repo").join("Proj");
        std::fs::create_dir_all(root.join("UE")).unwrap();
        let put = |p: PathBuf| {
            std::fs::write(&p, "\u{feff}/Proj/Out\r\n/Saved/\r\n").unwrap();
            List::new(Some(&p), &root)
        };
        let of = |l: &List| ["out", "saved", "ue/saved", "proj/out"].map(|p| l.hits(p, || true));
        assert_eq!(of(&put(d.join("Repo").join("i.txt"))), [true, false, false, false]);
        assert_eq!(of(&put(root.join("i.txt"))), [false, true, false, true]);
        assert_eq!(of(&put(root.join("UE").join("i.txt"))), [false, false, true, false]);
        std::fs::create_dir_all(d.join("Repo").join("Pro")).unwrap();
        assert_eq!(of(&put(d.join("Repo").join("Pro").join("i.txt"))), [false, true, false, true]);
        let l = put(root.join("i.txt"));
        assert!(!l.stale() && !List::default().stale());
        std::fs::write(root.join("i.txt"), "").unwrap();
        assert!(l.stale());
        assert_eq!(of(&List::new(Some(&root.join("i.txt")), &root)), [false; 4]);
        std::fs::remove_dir_all(&d).unwrap();
        assert!(l.stale() && !List::new(Some(&root.join("i.txt")), &root).stale());
    }
}
