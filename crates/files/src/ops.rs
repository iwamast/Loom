//! File operations, written down step by step so that they can be taken back.
use crate::bin;
use crate::win::{copy_file, exists, inside, move_file, same, stopped, why, why_io};
use std::collections::BTreeMap;
use std::path::{Path, PathBuf};
use std::rc::Rc;
use windows::Win32::Foundation::ERROR_NOT_SAME_DEVICE;

#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Choice {
    /// What was there goes to the recycle bin.
    Replace,
    /// Two folders become one; asks again for each file in both.
    Merge,
    KeepBoth,
    Skip,
    Cancel,
}

#[derive(Clone, Copy, Debug)]
pub struct Answer {
    pub choice: Choice,
    pub all: bool,
}

/// Something of that name is already there.
#[derive(Clone, Debug)]
pub struct Clash {
    pub from: PathBuf,
    pub to: PathBuf,
    pub from_dir: bool,
    pub to_dir: bool,
}

/// The side that shows progress and answers questions. Called from the working thread.
pub trait Host {
    fn cancelled(&self) -> bool {
        false
    }
    /// `total` is 0 as long as it is not known.
    fn progress(&self, _done: u64, _total: u64, _name: &str) {}
    fn ask(&self, c: &Clash) -> Answer;
    /// Called for every file or folder that got another path.
    fn moved(&self, _from: &Path, _to: &Path) {}
    /// Called for everything that went to the recycle bin, and came back from it.
    fn binned(&self, _path: &Path, _bin: &Path) {}
    fn restored(&self, _bin: &Path, _path: &Path) {}
}

/// Size and time of everything in a file or folder, to see whether it was touched since.
pub type Print = BTreeMap<PathBuf, (bool, u64, Option<std::time::SystemTime>)>;

#[derive(Clone, Debug)]
pub enum Step {
    Moved { from: PathBuf, to: PathBuf },
    Created { path: PathBuf, print: Print },
    Binned { path: PathBuf, bin: PathBuf },
}

#[derive(Clone, Debug, PartialEq)]
pub struct Failure {
    pub path: PathBuf,
    pub why: String,
}

#[derive(Debug, Default)]
pub struct Outcome {
    pub steps: Vec<Step>,
    pub failed: Vec<Failure>,
    pub cancelled: bool,
    /// What to select afterwards.
    pub made: Vec<PathBuf>,
    /// Of an undo: steps that could not be taken back.
    pub left: Vec<Step>,
}

#[derive(Clone, Copy, PartialEq, Debug)]
pub enum Mode {
    Copy,
    Move,
    /// Moves something of our own into place (unpacked files): to the user it is new.
    Adopt,
}

pub(crate) struct Run<'a> {
    pub host: &'a dyn Host,
    pub out: Outcome,
    /// The project folder: must stay where it is.
    root: Option<PathBuf>,
    files: Option<Choice>,
    dirs: Option<Choice>,
    done: u64,
    total: u64,
}

fn is_dir(p: &Path) -> bool {
    std::fs::symlink_metadata(p).is_ok_and(|m| m.is_dir())
}

fn is_link(p: &Path) -> bool {
    std::fs::symlink_metadata(p).is_ok_and(|m| m.file_type().is_symlink())
}

fn name(p: &Path) -> String {
    p.file_name().unwrap_or_default().to_string_lossy().into_owned()
}

fn list(dir: &Path) -> std::io::Result<Vec<PathBuf>> {
    std::fs::read_dir(dir)?.map(|e| e.map(|e| e.path())).collect()
}

pub fn print(p: &Path) -> Print {
    fn walk(p: &Path, rel: PathBuf, out: &mut Print) {
        let Ok(m) = std::fs::symlink_metadata(p) else { return };
        // The time of a folder changes when a virus check or a thumbnail file comes and goes; its contents count.
        let d = m.is_dir();
        out.insert(rel.clone(), if d { (true, 0, None) } else { (false, m.len(), m.modified().ok()) });
        if d {
            for c in list(p).unwrap_or_default() {
                let r = rel.join(c.file_name().unwrap());
                walk(&c, r, out);
            }
        }
    }
    let mut v = Print::new();
    walk(p, PathBuf::new(), &mut v);
    v
}

pub fn size(p: &Path) -> u64 {
    print(p).values().map(|v| v.1).sum()
}

/// `name (2).ext`, `name (3).ext`… until one is free.
pub fn free(p: &Path) -> PathBuf {
    if !exists(p) {
        return p.to_path_buf();
    }
    let n = name(p);
    let (stem, ext) = match n.rfind('.') {
        Some(i) if i > 0 && !is_dir(p) => n.split_at(i),
        _ => (n.as_str(), ""),
    };
    (2u32..).map(|i| p.with_file_name(format!("{stem} ({i}){ext}"))).find(|p| !exists(p)).unwrap()
}

/// Why Windows would not take `n` as a file name.
pub fn check_name(n: &str) -> Result<(), String> {
    if n.trim().is_empty() {
        return Err("名前を入れてください".into());
    }
    if let Some(c) = n.chars().find(|c| r#"<>:"/\|?*"#.contains(*c) || c.is_control()) {
        return Err(format!("名前に「{c}」は使えません"));
    }
    if n.ends_with(['.', ' ']) {
        return Err("名前の最後に「.」や空白は使えません".into());
    }
    if n.encode_utf16().count() > 255 {
        return Err("名前が長すぎます".into());
    }
    if reserved(n) {
        return Err(format!("「{n}」は Windows が使う名前です"));
    }
    Ok(())
}

pub(crate) fn reserved(n: &str) -> bool {
    let s = n.split('.').next().unwrap().trim_end().to_uppercase();
    ["CON", "PRN", "AUX", "NUL", "CONIN$", "CONOUT$"].contains(&s.as_str())
        || s.strip_prefix("COM").or(s.strip_prefix("LPT")).is_some_and(|d| d.chars().count() == 1 && "123456789¹²³".contains(d))
}

impl<'a> Run<'a> {
    pub fn new(host: &'a dyn Host, root: Option<&Path>) -> Self {
        Self { host, out: Outcome::default(), root: root.map(Path::to_path_buf), files: None, dirs: None, done: 0, total: 0 }
    }

    pub fn fail(&mut self, p: &Path, why: impl Into<String>) {
        self.out.failed.push(Failure { path: p.to_path_buf(), why: why.into() });
    }

    fn stop(&mut self) -> bool {
        self.out.cancelled |= self.host.cancelled();
        self.out.cancelled
    }

    /// Whether `p` holds the project and so must not be moved or deleted.
    fn guarded(&mut self, p: &Path) -> bool {
        let hit = self.root.as_ref().is_some_and(|r| inside(r, p));
        if hit {
            self.fail(p, "プロジェクトのフォルダ自体は、変更・移動・削除できません");
        }
        hit
    }

    fn ask(&mut self, from: &Path, to: &Path) -> Choice {
        let c = Clash { from: from.into(), to: to.into(), from_dir: is_dir(from), to_dir: is_dir(to) };
        let both = c.from_dir && c.to_dir;
        // A choice for files does not silently merge or replace folders.
        if let Some(a) = if both { self.dirs } else { self.files } {
            return a;
        }
        let a = self.host.ask(&c);
        let choice = if a.choice == Choice::Merge && !both { Choice::Skip } else { a.choice };
        if a.all {
            *if both { &mut self.dirs } else { &mut self.files } = Some(choice);
        }
        choice
    }

    /// Puts `from` at `to`. Tells whether all of it arrived.
    pub fn place(&mut self, from: &Path, to: &Path, mode: Mode, top: bool) -> bool {
        if self.stop() {
            return false;
        }
        let mut to = to.to_path_buf();
        // `rock.png` to `Rock.png` meets itself.
        let itself = mode == Mode::Move && same(from, &to);
        if exists(&to) && !itself {
            match self.ask(from, &to) {
                Choice::Cancel => {
                    self.out.cancelled = true;
                    return false;
                }
                Choice::Skip => return false,
                Choice::KeepBoth => to = free(&to),
                Choice::Merge => return self.merge(from, &to, mode, top),
                Choice::Replace => {
                    if inside(from, &to) {
                        self.fail(from, "置き換える相手が、元の項目を含むフォルダです");
                        return false;
                    }
                    if self.guarded(&to) || !self.discard(&to) {
                        return false;
                    }
                }
            }
        }
        let ok = match mode {
            Mode::Copy => self.copy(from, &to),
            Mode::Move | Mode::Adopt => match move_file(from, &to) {
                Ok(()) if mode == Mode::Adopt => {
                    self.out.steps.push(Step::Created { print: print(&to), path: to.clone() });
                    true
                }
                Ok(()) => {
                    self.host.moved(from, &to);
                    self.out.steps.push(Step::Moved { from: from.into(), to: to.clone() });
                    true
                }
                // To another drive: copy, and only then put the original into the bin.
                Err(e) if e == ERROR_NOT_SAME_DEVICE => self.copy(from, &to) && self.discard(from),
                Err(e) => {
                    self.fail(from, why(e));
                    false
                }
            },
        };
        if top && exists(&to) {
            self.out.made.push(to);
        }
        ok
    }

    fn merge(&mut self, from: &Path, to: &Path, mode: Mode, top: bool) -> bool {
        if inside(to, from) || inside(from, to) {
            self.fail(from, "フォルダを、自分の中のフォルダとはまとめられません");
            return false;
        }
        let v = match list(from) {
            Ok(v) => v,
            Err(e) => {
                self.fail(from, why_io(&e));
                return false;
            }
        };
        let mut ok = true;
        for c in v {
            ok &= self.place(&c, &to.join(c.file_name().unwrap()), mode, false);
        }
        if mode == Mode::Move && list(from).is_ok_and(|v| v.is_empty()) {
            ok &= self.discard(from);
        }
        if top {
            self.out.made.push(to.into());
        }
        ok
    }

    /// Into the recycle bin.
    fn discard(&mut self, p: &Path) -> bool {
        self.discard_all(vec![p.to_path_buf()]) == 1
    }

    fn discard_all(&mut self, paths: Vec<PathBuf>) -> usize {
        let mut ready = vec![];
        for p in paths {
            if !exists(&p) {
                self.fail(&p, "見つかりません");
            } else if let Err(e) = bin::check(&p, size(&p)) {
                self.fail(&p, e);
            } else {
                ready.push(p);
            }
        }
        let mut n = 0;
        // In portions, so that cancelling does not have to wait for the shell to take in thousands of items.
        for part in ready.chunks(100) {
            if self.stop() {
                break;
            }
            // Safe: `put` returns only after the last call of `go`.
            let host: &'static dyn Host = unsafe { std::mem::transmute(self.host) };
            let go = Rc::new(move |_: &Path| !host.cancelled());
            for (p, r) in bin::put(part, go) {
                match r {
                    Ok(bin) => {
                        n += 1;
                        self.done += 1;
                        self.host.progress(self.done, self.total, &name(&p));
                        self.host.binned(&p, &bin);
                        self.out.steps.push(Step::Binned { path: p, bin });
                    }
                    Err(e) => self.fail(&p, e),
                }
            }
        }
        n
    }

    /// `to` must be free. What was copied before a failure stays and is written down.
    fn copy(&mut self, from: &Path, to: &Path) -> bool {
        let ok = self.copy_tree(from, to);
        if exists(to) {
            self.out.steps.push(Step::Created { print: print(to), path: to.into() });
        }
        ok
    }

    fn copy_tree(&mut self, from: &Path, to: &Path) -> bool {
        if self.stop() {
            return false;
        }
        if is_link(from) {
            self.fail(from, "リンクはコピーしません");
            return false;
        }
        if is_dir(from) {
            let v = match std::fs::create_dir(to).and_then(|()| list(from)) {
                Ok(v) => v,
                Err(e) => {
                    self.fail(from, why_io(&e));
                    return false;
                }
            };
            return v.iter().fold(true, |ok, c| self.copy_tree(c, &to.join(c.file_name().unwrap())) && ok);
        }
        let (host, base, total, n) = (self.host, self.done, self.total, name(from));
        let mut last = 0;
        let r = copy_file(from, to, &mut |b| {
            last = b;
            host.progress(base + b, total, &n);
            !host.cancelled()
        });
        self.done += last;
        match r {
            Ok(()) => true,
            Err(e) => {
                if stopped(e) {
                    self.out.cancelled = true;
                } else {
                    self.fail(from, why(e));
                }
                false
            }
        }
    }
}

/// Moves or copies `items` into the folder `to`.
pub fn transfer(items: &[PathBuf], to: &Path, copy: bool, root: Option<&Path>, host: &dyn Host) -> Outcome {
    let mut r = Run::new(host, root);
    let mode = if copy { Mode::Copy } else { Mode::Move };
    if copy {
        r.total = items.iter().map(|p| size(p)).sum();
    }
    for (i, p) in items.iter().enumerate() {
        if r.stop() {
            break;
        }
        if !copy {
            host.progress(i as u64, items.len() as u64, &name(p));
        }
        let Some(n) = p.file_name() else {
            r.fail(p, "ドライブ自体は扱えません");
            continue;
        };
        if !exists(p) {
            r.fail(p, "見つかりません");
        } else if inside(to, p) {
            r.fail(p, "フォルダを、自分自身の中には移動・コピーできません");
        } else if !copy && r.guarded(p) {
        } else if p.parent().is_some_and(|d| same(d, to)) {
            // Moving to where it is does nothing; copying makes a second one.
            if copy {
                let f = free(&to.join(n));
                r.place(p, &f, mode, true);
            }
        } else {
            r.place(p, &to.join(n), mode, true);
        }
    }
    r.out
}

pub fn rename(p: &Path, new: &str, root: Option<&Path>, host: &dyn Host) -> Outcome {
    let mut r = Run::new(host, root);
    if let Err(e) = check_name(new) {
        r.fail(p, e);
    } else if !exists(p) {
        r.fail(p, "見つかりません");
    } else if !r.guarded(p) && name(p) != new {
        r.place(p, &p.with_file_name(new), Mode::Move, true);
    }
    r.out
}

/// Gives several files of one folder new names: all of them, or none. Nothing is asked and nothing is replaced.
pub fn rename_all(items: &[(PathBuf, String)], root: Option<&Path>, host: &dyn Host) -> Outcome {
    let mut r = Run::new(host, root);
    let to = |i: usize| items[i].0.with_file_name(&items[i].1);
    let mut seen = std::collections::HashSet::new();
    for (i, (p, new)) in items.iter().enumerate() {
        if let Err(e) = check_name(new) {
            r.fail(p, e);
        } else if !exists(p) {
            r.fail(p, "見つかりません");
        } else if !r.guarded(p) && (!seen.insert(new.to_lowercase()) || exists(&to(i)) && !same(p, &to(i))) {
            r.fail(p, format!("「{new}」は、もうあります"));
        }
    }
    if !r.out.failed.is_empty() {
        return r.out;
    }
    let mut done = vec![];
    for (i, (p, new)) in items.iter().enumerate().filter(|(_, (p, new))| name(p) != *new) {
        host.progress(i as u64, items.len() as u64, new);
        if r.stop() {
            break;
        }
        if let Err(e) = move_file(p, &to(i)) {
            r.fail(p, format!("{}（ほかの画像も元の名前に戻しました）", why(e)));
            break;
        }
        host.moved(p, &to(i));
        done.push((p.clone(), to(i)));
    }
    if r.out.failed.is_empty() && !r.out.cancelled {
        r.out.made = (0..items.len()).map(to).collect();
        r.out.steps = done.into_iter().map(|(from, to)| Step::Moved { from, to }).collect();
        return r.out;
    }
    for (from, to) in done.into_iter().rev() {
        match move_file(&to, &from) {
            Ok(()) => host.moved(&to, &from),
            // It can still be taken back by hand, or with Ctrl+Z.
            Err(e) => {
                r.fail(&to, format!("元の名前「{}」に戻せませんでした: {}", name(&from), why(e)));
                r.out.steps.push(Step::Moved { from, to });
            }
        }
    }
    if let Some(f) = r.out.failed.first_mut().filter(|_| !r.out.steps.is_empty()) {
        f.why = f.why.replace("（ほかの画像も元の名前に戻しました）", "");
    }
    r.out
}

pub fn new_folder(parent: &Path, host: &dyn Host) -> Outcome {
    let mut r = Run::new(host, None);
    let p = free(&parent.join("新しいフォルダー"));
    match std::fs::create_dir(&p) {
        Ok(()) => {
            r.out.steps.push(Step::Created { print: print(&p), path: p.clone() });
            r.out.made.push(p);
        }
        Err(e) => r.fail(&p, why_io(&e)),
    }
    r.out
}

/// Moves `items` into a folder that is made for them in `parent`.
pub fn gather(items: &[PathBuf], parent: &Path, root: Option<&Path>, host: &dyn Host) -> Outcome {
    let mut o = new_folder(parent, host);
    let Some(p) = o.made.first().cloned() else { return o };
    let m = transfer(items, &p, false, root, host);
    (o.failed, o.cancelled) = (m.failed, m.cancelled);
    // Nothing could be moved: the empty folder is of no use. It goes only while it is empty.
    if m.steps.is_empty() && std::fs::remove_dir(&p).is_ok() {
        (o.steps, o.made) = (vec![], vec![]);
    }
    o.steps.extend(m.steps);
    o
}

pub fn recycle(items: &[PathBuf], root: Option<&Path>, host: &dyn Host) -> Outcome {
    let mut r = Run::new(host, root);
    r.total = items.len() as u64;
    let v = items.iter().filter(|p| !r.guarded(p)).cloned().collect();
    r.discard_all(v);
    r.out
}

/// Takes `steps` back, last one first. The outcome's own steps do them again.
pub fn undo(steps: &[Step], host: &dyn Host) -> Outcome {
    let mut r = Run::new(host, None);
    r.total = steps.len() as u64;
    let mut ok = vec![false; steps.len()];
    let mut i = steps.len();
    while i > 0 && !r.stop() {
        i -= 1;
        match &steps[i] {
            Step::Moved { from, to } => {
                if !exists(to) {
                    r.fail(to, "見つからないため、元の場所に戻せません");
                } else if exists(from) && !same(from, to) {
                    r.fail(to, format!("元の場所に「{}」があるため、戻しませんでした", name(from)));
                } else if let Err(e) = move_file(to, from) {
                    r.fail(to, why(e));
                } else {
                    ok[i] = true;
                    host.moved(to, from);
                    r.out.steps.push(Step::Moved { from: to.clone(), to: from.clone() });
                    r.out.made.push(from.clone());
                }
            }
            Step::Binned { path, bin } => {
                if !exists(bin) {
                    r.fail(path, "ごみ箱に見つからないため、戻せません");
                } else if exists(path) {
                    r.fail(path, "同じ名前のものがあるため、ごみ箱から戻しませんでした");
                } else if !path.parent().is_some_and(exists) {
                    r.fail(path, "元のフォルダがないため、ごみ箱から戻せません");
                } else if let Err(e) = bin::take(bin, path) {
                    r.fail(path, e);
                } else {
                    ok[i] = true;
                    host.restored(bin, path);
                    r.out.steps.push(Step::Created { print: print(path), path: path.clone() });
                    r.out.made.push(path.clone());
                }
            }
            Step::Created { .. } => {
                // Neighbours go to the bin together, which is much faster.
                let end = i + 1;
                while i > 0 && matches!(steps[i - 1], Step::Created { .. }) {
                    i -= 1;
                }
                let mut v = vec![];
                for (path, was) in steps[i..end].iter().rev().filter_map(|s| if let Step::Created { path, print } = s { Some((path, print)) } else { None }) {
                    if !exists(path) {
                        r.fail(path, "すでにありません");
                    } else if print(path) != *was {
                        r.fail(path, "その後に変更されているため、残しました");
                    } else {
                        v.push(path.clone());
                    }
                }
                let at = r.out.steps.len();
                r.discard_all(v);
                let gone: std::collections::HashSet<&PathBuf> = r.out.steps[at..].iter().filter_map(|s| if let Step::Binned { path, .. } = s { Some(path) } else { None }).collect();
                for (n, s) in steps[i..end].iter().enumerate() {
                    ok[i + n] = matches!(s, Step::Created { path, .. } if gone.contains(path));
                }
            }
        }
        r.done = (steps.len() - i) as u64;
        host.progress(r.done, r.total, "");
    }
    r.out.left = steps.iter().zip(ok).filter(|(_, ok)| !ok).map(|(s, _)| s.clone()).collect();
    r.out
}
