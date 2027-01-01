//! Where the user's own data lies, moving it elsewhere, and the caches of all projects.
use crate::project::{base_roots, is_key_of, read_json, write_json};
use anyhow::{Context, Result, bail};
use serde::{Deserialize, Serialize};
use std::path::{Path, PathBuf};
use std::sync::RwLock;

/// Always in the first place, and tells where the data went.
const LOCATION: &str = "location.json";
/// Lies in every folder that data was moved to: an empty folder where a drive used to be is not taken for it.
const MARK: &str = "loom-data.json";
/// The same in folders that data was moved to by older versions.
const OLD_MARK: &str = "cliotheca-data.json";
const KNOWN: [&str; 7] = [MARK, OLD_MARK, "recent.json", "layout.json", "menu.json", "menus.json", "settings.json"];
const COPYING: &str = ".loom-copy-";

const NAME: &str = "Loom";
/// What Loom was called until the end of 2026. Its folders had this name a little longer.
const OLD_NAME: &str = "Cliotheca";

/// The folders for personal data and for caches. Those with the old name get the new one, with all that is in them.
/// While another Loom has a project open they cannot be renamed, and are used as they are until the next start.
pub(crate) fn renamed(roaming: &Path, local: &Path) -> (PathBuf, PathBuf) {
    // Caches first: an open project holds its own. They can be made again, so any that are there already will do.
    let caches = rename(local, |d| is_empty(d).is_ok_and(|e| !e));
    let free = caches == local.join(NAME);
    // Another program may have a folder of this name too. `settings.json` alone does not tell whose it is.
    let ours = |d: &Path| [LOCATION, MARK, OLD_MARK, "recent.json", "layout.json", "menu.json", "menus.json"].iter().any(|k| d.join(k).is_file());
    let old = roaming.join(OLD_NAME);
    let data = if free || ours(&roaming.join(NAME)) || !old.is_dir() { rename(roaming, ours) } else { old };
    (data, caches)
}

fn rename(parent: &Path, ours: impl Fn(&Path) -> bool) -> PathBuf {
    let (old, new) = (parent.join(OLD_NAME), parent.join(NAME));
    if !old.is_dir() || ours(&new) {
        return new;
    }
    // Only an empty folder can be removed like this.
    let _ = std::fs::remove_dir(&new);
    if std::fs::rename(&old, &new).is_ok() || !old.is_dir() { new } else { old }
}

#[derive(Default, Serialize, Deserialize)]
#[serde(default)]
struct Location {
    dir: Option<PathBuf>,
}

/// The place in use when it is not the first one.
static MOVED: RwLock<Option<PathBuf>> = RwLock::new(None);

fn is_home(d: &Path) -> bool {
    d.join(MARK).is_file() || d.join(OLD_MARK).is_file()
}

fn moved_to(base: &Path) -> Result<Option<PathBuf>> {
    Ok(read_json::<Location>(&base.join(LOCATION)).context("個人データの保存先を書いたファイルを読めません")?.unwrap_or_default().dir)
}

/// An error when the data was moved to a place that is not there now: nothing may be written then.
pub fn home_in(base: &Path) -> Result<PathBuf> {
    let Some(d) = moved_to(base)? else { return Ok(base.to_path_buf()) };
    *MOVED.write().unwrap() = Some(d.clone());
    if !is_home(&d) {
        bail!("個人データの保存先が見つかりません: {}", d.display());
    }
    Ok(d)
}

/// Before something is written, or taken for empty.
pub(crate) fn guard(file: &Path) -> Result<()> {
    match &*MOVED.read().unwrap() {
        Some(d) if file.starts_with(d) && !is_home(d) => bail!("個人データの保存先が見つかりません: {}", d.display()),
        _ => Ok(()),
    }
}

pub fn first_place() -> Result<PathBuf> {
    Ok(base_roots()?.0)
}

/// The first place, and where the data is said to be now.
pub fn places() -> Result<(PathBuf, PathBuf)> {
    let base = base_roots()?.0;
    let now = moved_to(&base)?.unwrap_or_else(|| base.clone());
    Ok((base, now))
}

/// From now on the data is looked for in `dir`.
pub fn use_home(base: &Path, dir: &Path) -> Result<()> {
    let dir = (dir != base).then(|| dir.to_path_buf());
    if let Some(d) = &dir {
        if !is_home(d) {
            write_mark(d)?;
        }
    }
    if dir.is_some() || base.join(LOCATION).exists() {
        write_json(&base.join(LOCATION), &Location { dir: dir.clone() })?;
    }
    *MOVED.write().unwrap() = dir;
    Ok(())
}

fn write_mark(d: &Path) -> Result<()> {
    std::fs::write(d.join(MARK), "{\n  \"about\": \"Loom の個人データ（設定、お気に入り、タグなど）\"\n}\n").with_context(|| d.display().to_string())
}

fn is_empty(d: &Path) -> std::io::Result<bool> {
    Ok(std::fs::read_dir(d)?.next().is_none())
}

/// The folder that data would go to when the user picks `picked`, and whether there is data already.
pub fn target(base: &Path, now: &Path, picked: &Path) -> Result<(PathBuf, bool)> {
    let known = |d: &Path| KNOWN.iter().any(|k| d.join(k).is_file());
    let (dir, used) = if known(picked) || picked == base {
        (picked.to_path_buf(), known(picked))
    } else if picked.parent().is_some() && is_empty(picked)? {
        (picked.to_path_buf(), false)
    } else {
        let (d, old) = (picked.join(NAME), picked.join(OLD_NAME));
        let d = if !known(&d) && known(&old) { old } else { d };
        let used = known(&d);
        if !used && d.exists() && !is_empty(&d)? {
            bail!("「{}」には別のものが入っています。ほかの場所を選んでください", d.display());
        }
        (d, used)
    };
    let low = |p: &Path| PathBuf::from(p.to_string_lossy().to_lowercase());
    let (a, b) = (low(&dir), low(now));
    if a == b {
        bail!("いまの保存先と同じ場所です");
    }
    // The first place holds nothing else, so going back to it is fine.
    if a.starts_with(&b) || b.starts_with(&a) {
        bail!("いまの保存先の中や外側には移せません。ほかの場所を選んでください");
    }
    Ok((dir, used))
}

/// Everything in `dir`, relative to it. Links are not followed.
fn files(dir: &Path) -> Result<Vec<PathBuf>> {
    let (mut out, mut todo) = (vec![], vec![PathBuf::new()]);
    while let Some(d) = todo.pop() {
        for e in std::fs::read_dir(dir.join(&d)).with_context(|| dir.join(&d).display().to_string())? {
            let e = e?;
            let (rel, t) = (d.join(e.file_name()), e.file_type()?);
            if t.is_dir() {
                todo.push(rel);
            } else if t.is_file() && !(d.as_os_str().is_empty() && [LOCATION, MARK, OLD_MARK].iter().any(|x| e.file_name() == *x)) {
                out.push(rel);
            }
        }
    }
    out.sort();
    Ok(out)
}

/// Copies everything in `from` to the empty folder `stage`, and compares every byte.
pub(crate) fn copy_checked(from: &Path, stage: &Path) -> Result<()> {
    let all = files(from)?;
    for f in &all {
        let at = stage.join(f);
        std::fs::create_dir_all(at.parent().unwrap())?;
        std::fs::copy(from.join(f), &at).with_context(|| format!("{} を写せません", f.display()))?;
    }
    if files(stage)? != all || files(from)? != all {
        bail!("写している間に内容が変わりました。もう一度試してください");
    }
    for f in &all {
        if std::fs::read(from.join(f))? != std::fs::read(stage.join(f))? {
            bail!("{} の写しが元と一致しません。もう一度試してください", f.display());
        }
    }
    Ok(())
}

/// Copies the data of `from` to `to` and compares every byte before it counts. `from` stays as it is.
/// What is at `to` already is kept under another name, which is returned.
pub fn copy_home(from: &Path, to: &Path) -> Result<Option<PathBuf>> {
    let secs = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH)?.as_secs();
    let parent = to.parent().context("ドライブの直下には置けません")?;
    std::fs::create_dir_all(parent).with_context(|| format!("{} を作れません", parent.display()))?;
    let stage = parent.join(format!("{COPYING}{}-{secs}", std::process::id()));
    std::fs::create_dir(&stage).with_context(|| format!("{} に書き込めません", parent.display()))?;
    let copy = || -> Result<()> {
        copy_checked(from, &stage)?;
        write_mark(&stage)
    };
    let done = copy().and_then(|_| {
        let mut aside = None;
        if to.exists() {
            if is_empty(to)? {
                std::fs::remove_dir(to)?;
            } else {
                let name = to.file_name().context("no name")?.to_string_lossy().into_owned();
                let old = parent.join(format!("{name}.old-{secs}"));
                std::fs::rename(to, &old).with_context(|| format!("{} の名前を変えられません", to.display()))?;
                aside = Some(old);
            }
        }
        if let Err(e) = std::fs::rename(&stage, to) {
            if let Some(old) = &aside {
                let _ = std::fs::rename(old, to);
            }
            return Err(e).with_context(|| format!("{} に置けません", to.display()));
        }
        Ok(aside)
    });
    if done.is_err() {
        // Made just now, by this very call.
        let _ = std::fs::remove_dir_all(&stage);
    }
    done
}

// ---- caches ----

/// The cache of one project, by the name of its folder.
#[derive(Clone, Debug, PartialEq)]
pub struct Cache {
    pub key: String,
    pub size: u64,
    /// The folder of the project, as far as it was noted.
    pub place: Option<PathBuf>,
}

/// In each cache, and gone with it: where its project lies. Older versions do not look at it.
const PLACE: &str = "place.txt";

pub(crate) fn write_place(cache: &Path, root: &Path) {
    let (file, root) = (cache.join(PLACE), root.to_string_lossy());
    if std::fs::read_to_string(&file).ok().as_deref() != Some(&*root) {
        // Only for telling caches apart: it can do without.
        let _ = std::fs::write(file, root.as_bytes());
    }
}

/// For a cache from before there were such notes.
pub(crate) fn note_place(local: &Path, root: &Path) {
    let own = std::fs::read_dir(local).into_iter().flatten().flatten().find(|e| is_key_of(&e.file_name().to_string_lossy(), root));
    if let Some(cache) = own.map(|e| e.path().join("cache")).filter(|c| c.is_dir()) {
        write_place(&cache, root);
    }
}

pub(crate) fn place_of(cache: &Path, key: &str) -> Option<PathBuf> {
    std::fs::read_to_string(cache.join(PLACE)).ok().map(PathBuf::from).filter(|p| is_key_of(key, p))
}

fn size(d: &Path) -> u64 {
    let (mut n, mut todo) = (0, vec![d.to_path_buf()]);
    while let Some(d) = todo.pop() {
        for e in std::fs::read_dir(d).into_iter().flatten().flatten() {
            match e.file_type() {
                Ok(t) if t.is_dir() => todo.push(e.path()),
                Ok(t) if t.is_file() => n += e.metadata().map_or(0, |m| m.len()),
                _ => {}
            }
        }
    }
    n
}

pub fn caches_in(local: &Path) -> Vec<Cache> {
    let mut v: Vec<_> = std::fs::read_dir(local).into_iter().flatten().flatten().filter(|e| e.path().join("cache").is_dir()).map(|e| {
        let (key, dir) = (e.file_name().to_string_lossy().into_owned(), e.path().join("cache"));
        Cache { place: place_of(&dir, &key), size: size(&dir), key }
    }).collect();
    v.sort_by(|a, b| b.size.cmp(&a.size).then_with(|| a.key.cmp(&b.key)));
    v
}

pub fn caches() -> Result<Vec<Cache>> {
    Ok(caches_in(&base_roots()?.1))
}

/// Deletes the cache of a project that is not open. Nothing but the folder `cache` in it is touched.
pub fn drop_cache(local: &Path, key: &str) -> Result<()> {
    let plain = !key.is_empty() && !key.contains(['/', '\\', ':']) && key != "." && key != "..";
    let d = local.join(key).join("cache");
    if !plain || !d.join("thumbs").is_dir() {
        bail!("キャッシュのフォルダではありません: {key}");
    }
    std::fs::remove_dir_all(&d).context("キャッシュを削除できません（ほかのウィンドウで開いているかもしれません）")
}

pub fn drop_cache_of(key: &str) -> Result<()> {
    drop_cache(&base_roots()?.1, key)
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::fs;

    fn put(p: PathBuf, s: &str) {
        fs::create_dir_all(p.parent().unwrap()).unwrap();
        fs::write(p, s).unwrap();
    }

    #[test]
    fn moving_copies_checks_and_keeps_the_old_data() {
        let d = tempfile::tempdir().unwrap();
        let (base, new) = (d.path().join("App/Loom"), d.path().join("Else"));
        put(base.join("recent.json"), "{}");
        put(base.join("P_1/pref/marks.json"), "tags");
        fs::create_dir_all(&new).unwrap();
        assert_eq!(home_in(&base).unwrap(), base);
        // An empty folder is used itself; in one with other things a folder of its own is made.
        assert_eq!(target(&base, &base, &new).unwrap(), (new.clone(), false));
        put(d.path().join("Full/x.txt"), "x");
        assert_eq!(target(&base, &base, &d.path().join("Full")).unwrap(), (d.path().join("Full/Loom"), false));
        assert!(target(&base, &base, &base).is_err() && target(&base, &base, &base.join("P_1")).is_err());
        assert_eq!(copy_home(&base, &new).unwrap(), None);
        assert_eq!(home_in(&base).unwrap(), base, "nothing changes before the switch");
        use_home(&base, &new).unwrap();
        assert_eq!(home_in(&base).unwrap(), new);
        assert_eq!((fs::read_to_string(new.join("P_1/pref/marks.json")).unwrap(), fs::read_to_string(base.join("P_1/pref/marks.json")).unwrap()), ("tags".into(), "tags".into()));
        assert!(!new.join(LOCATION).exists());

        // The drive is gone, or an empty folder is left of it: an error, and nothing is written there.
        let away = d.path().join("Away");
        fs::rename(&new, &away).unwrap();
        assert!(home_in(&base).is_err());
        fs::create_dir(&new).unwrap();
        assert!(home_in(&base).is_err());
        assert!(write_json(&new.join("P_1/pref/marks.json"), &1).is_err() && is_empty(&new).unwrap());
        fs::remove_dir(&new).unwrap();
        fs::rename(&away, &new).unwrap();

        // Back again, where the old data still is: it is kept under another name.
        put(new.join("P_1/pref/marks.json"), "more");
        assert_eq!(target(&base, &new, &base).unwrap(), (base.clone(), true));
        let old = copy_home(&new, &base).unwrap().unwrap();
        use_home(&base, &base).unwrap();
        assert_eq!(home_in(&base).unwrap(), base);
        assert_eq!((fs::read_to_string(base.join("P_1/pref/marks.json")).unwrap(), fs::read_to_string(old.join("P_1/pref/marks.json")).unwrap()), ("more".into(), "tags".into()));
        assert!(!fs::read_dir(d.path().join("App")).unwrap().flatten().any(|e| e.file_name().to_string_lossy().starts_with(COPYING)));
    }

    #[test]
    fn folders_with_the_old_name_are_renamed() {
        let d = tempfile::tempdir().unwrap();
        let (r, l) = (d.path().join("Roaming"), d.path().join("Local"));
        let (old, new) = ((r.join(OLD_NAME), l.join(OLD_NAME)), (r.join(NAME), l.join(NAME)));
        // Nothing yet: the new name, and nothing is made.
        assert_eq!(renamed(&r, &l), new);
        assert!(!r.exists() && !l.exists());

        // A project is open elsewhere: both stay until it is closed.
        put(old.0.join("recent.json"), "mine");
        put(old.0.join("P_1/pref/marks.json"), "tags");
        put(old.1.join("P_1/cache/catalog.db"), "db");
        let open = fs::File::open(old.1.join("P_1/cache/catalog.db")).unwrap();
        assert_eq!(renamed(&r, &l), old);
        assert!(!new.0.exists() && !new.1.exists());
        drop(open);
        assert_eq!(renamed(&r, &l), new);
        assert!(!old.0.exists() && !old.1.exists());
        assert_eq!((fs::read_to_string(new.0.join("P_1/pref/marks.json")).unwrap(), fs::read_to_string(new.1.join("P_1/cache/catalog.db")).unwrap()), ("tags".into(), "db".into()));

        // An old version has run again since: what it left is neither used nor touched.
        put(old.0.join("recent.json"), "later");
        put(old.1.join("P_1/cache/catalog.db"), "later");
        assert_eq!(renamed(&r, &l), new);
        assert_eq!((fs::read_to_string(new.0.join("recent.json")).unwrap(), fs::read_to_string(old.0.join("recent.json")).unwrap()), ("mine".into(), "later".into()));
    }

    #[test]
    fn a_folder_of_another_program_is_left_alone() {
        let d = tempfile::tempdir().unwrap();
        let (r, l) = (d.path().join("Roaming"), d.path().join("Local"));
        put(r.join(OLD_NAME).join("recent.json"), "mine");
        put(r.join(NAME).join("settings.json"), "theirs");
        assert_eq!(renamed(&r, &l), (r.join(OLD_NAME), l.join(NAME)));
        assert_eq!(fs::read_to_string(r.join(NAME).join("settings.json")).unwrap(), "theirs");
        // An empty one is in nobody's way.
        fs::remove_file(r.join(NAME).join("settings.json")).unwrap();
        assert_eq!(renamed(&r, &l).0, r.join(NAME));
        assert_eq!(fs::read_to_string(r.join(NAME).join("recent.json")).unwrap(), "mine");
    }

    #[test]
    fn data_moved_by_an_older_version_is_found() {
        let d = tempfile::tempdir().unwrap();
        put(d.path().join("Else/Cliotheca/recent.json"), "{}");
        let base = d.path().join("App/Loom");
        assert_eq!(target(&base, &base, &d.path().join("Else")).unwrap(), (d.path().join("Else/Cliotheca"), true));
        put(base.join(LOCATION), &serde_json::to_string(&Location { dir: Some(d.path().join("Else/Cliotheca")) }).unwrap());
        assert!(home_in(&base).is_err(), "nothing tells that it is the data");
        put(d.path().join("Else/Cliotheca").join(OLD_MARK), "{}");
        assert_eq!(home_in(&base).unwrap(), d.path().join("Else/Cliotheca"));
    }

    #[test]
    fn caches_know_their_projects() {
        let d = tempfile::tempdir().unwrap();
        let (root, local) = (d.path().join("P"), d.path().join("Local"));
        fs::create_dir(&root).unwrap();
        let p = crate::Project::open_in(&root, &d.path().join("Roaming"), &local).unwrap();
        let place = || caches_in(&local)[0].place.clone();
        assert_eq!(place(), Some(p.root.clone()));
        // Made by an older version; or the note is about something else.
        fs::write(p.cache_dir.join(PLACE), "X:/Other").unwrap();
        assert_eq!(place(), None);
        fs::remove_file(p.cache_dir.join(PLACE)).unwrap();
        note_place(&local, &p.root);
        assert_eq!(place(), Some(p.root));
    }

    #[test]
    fn only_caches_are_deleted() {
        let d = tempfile::tempdir().unwrap();
        put(d.path().join("P_1/cache/thumbs/aa/1.jpg"), "12345");
        put(d.path().join("P_1/keep.txt"), "x");
        put(d.path().join("Other/file"), "x");
        assert_eq!(caches_in(d.path()), [Cache { key: "P_1".into(), size: 5, place: None }]);
        for bad in ["", "..", "Other", "P_1/cache", r"..\x"] {
            assert!(drop_cache(d.path(), bad).is_err());
        }
        drop_cache(d.path(), "P_1").unwrap();
        assert!(d.path().join("P_1/keep.txt").exists() && !d.path().join("P_1/cache").exists() && d.path().join("Other/file").exists());
    }
}
