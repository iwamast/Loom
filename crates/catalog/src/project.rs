use anyhow::{Context, Result, bail};
use serde::{Deserialize, Serialize, de::DeserializeOwned};
use std::collections::BTreeMap;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU32, Ordering};
use std::time::{Duration, Instant};
use serde_json::Value;
use crate::EndRow;

thread_local! {
    static OWN_DATA: std::cell::RefCell<Option<PathBuf>> = const { std::cell::RefCell::new(None) };
}

/// Only for tests, which run side by side in one process: this thread has its data here.
pub fn use_data_dir(d: &Path) {
    OWN_DATA.set(Some(d.into()));
}

/// (roaming, local) folders as Windows gives them. `LOOM_DATA_DIR` redirects both, for tests.
pub(crate) fn base_roots() -> Result<(PathBuf, PathBuf)> {
    if let Some(d) = OWN_DATA.with_borrow(|d| d.clone()).or_else(|| std::env::var_os("LOOM_DATA_DIR").map(PathBuf::from)) {
        return Ok((d.join("Roaming"), d.join("Local")));
    }
    // Settled once: as long as this runs, everything is read from and written to the same place.
    static ROOTS: std::sync::OnceLock<(PathBuf, PathBuf)> = std::sync::OnceLock::new();
    if let Some(r) = ROOTS.get() {
        return Ok(r.clone());
    }
    let get = |k: &str| std::env::var_os(k).map(PathBuf::from).with_context(|| format!("{k} is not set"));
    let (roaming, local) = (get("APPDATA")?, get("LOCALAPPDATA")?);
    Ok(ROOTS.get_or_init(|| crate::home::renamed(&roaming, &local)).clone())
}

/// (personal data, caches). The first may have been moved elsewhere by the user.
fn mark(root: &Path) -> String {
    format!("{:08x}", crate::fnv1a(&[root.to_string_lossy().to_lowercase().as_bytes()]) as u32)
}

/// What the project at `root` is called. Nothing if the folder is not there. Can take long.
pub fn name_at(root: &Path) -> Option<String> {
    root.is_dir().then(|| read_json::<SharedConfig>(&shared_file(root)).ok().flatten().and_then(|c| c.name).filter(|n| !n.trim().is_empty()).unwrap_or_else(|| folder_name(root)))
}

pub fn folder_name(root: &Path) -> String {
    root.file_name().map_or_else(|| root.display().to_string(), |n| n.to_string_lossy().into_owned())
}

/// Whether `key` names the folders of the project at `root`.
pub fn is_key_of(key: &str, root: &Path) -> bool {
    key.rsplit_once('_').is_some_and(|k| k.1 == mark(root))
}

pub fn data_roots() -> Result<(PathBuf, PathBuf)> {
    let (roaming, local) = base_roots()?;
    Ok((crate::home::home_in(&roaming)?, local))
}

pub const SHARED: &str = "loom.project.json";
/// What it was called until the end of 2026.
const OLD_SHARED: &str = "cliotheca.project.json";

/// The file `name` in `dir`, or the one with the old name as long as there is no other.
pub fn named(dir: &Path, name: &str, old: &str) -> PathBuf {
    let (new, old) = (dir.join(name), dir.join(old));
    if !new.exists() && old.exists() { old } else { new }
}

/// The shared settings of the project at `root` are here, or will be.
pub fn shared_file(root: &Path) -> PathBuf {
    named(root, SHARED, OLD_SHARED)
}

/// Optional, team-shared settings at `<root>/loom.project.json`. Written only when the user says so.
#[derive(Clone, Debug, Default, Serialize, Deserialize)]
#[serde(default)]
pub struct SharedConfig {
    /// Display name; the root folder's name when absent.
    pub name: Option<String>,
    /// File or folder names to leave out of the catalog, in addition to the built-in ones.
    pub ignore: Vec<String>,
    /// Environment variable that stands for the root in other programs, without `$`.
    pub variable: Option<String>,
    /// How models are lit in their window.
    #[serde(deserialize_with = "lenient", skip_serializing_if = "Option::is_none")]
    pub viewer_light: Option<ModelLight>,
    /// The project of Unreal Engine whose materials are shown: below the root with `/`, or a whole path.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub ue_project: Option<String>,
    /// What the ends of the names of textures mean; none for the first table.
    #[serde(deserialize_with = "lenient_rows", skip_serializing_if = "Option::is_none")]
    pub texture_ends: Option<Vec<EndRow>>,
}

/// Light around a model.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct ModelLight {
    /// A panorama: below the root with `/`, or a whole path if it is elsewhere.
    pub image: Option<String>,
    /// Degrees to the right.
    pub turn: f32,
    /// In stops.
    pub brightness: f32,
    /// The panorama is seen behind the model.
    pub background: bool,
}

/// What cannot be understood here must not keep the project from being opened.
fn lenient<'de, D: serde::Deserializer<'de>>(d: D) -> Result<Option<ModelLight>, D::Error> {
    let v = serde_json::Value::deserialize(d)?;
    let light: Option<ModelLight> = serde_json::from_value(v).ok();
    Ok(light.map(|l| {
        let sane = |v: f32, r: std::ops::RangeInclusive<f32>| if v.is_finite() { v.clamp(*r.start(), *r.end()) } else { 0.0 };
        ModelLight { turn: sane(l.turn, 0.0..=360.0), brightness: sane(l.brightness, -4.0..=4.0), image: l.image.filter(|i| !i.is_empty()), ..l }
    }))
}

fn lenient_rows<'de, D: serde::Deserializer<'de>>(d: D) -> Result<Option<Vec<EndRow>>, D::Error> {
    let v = Value::deserialize(d)?;
    let rows: Option<Vec<EndRow>> = serde_json::from_value(v).ok();
    Ok(rows.map(|v| v.into_iter().map(|r| EndRow { ends: crate::read_ends(&r.ends.join(",")), ..r }).filter(|r| !r.ends.is_empty()).collect()))
}

pub fn valid_variable(s: &str) -> bool {
    !s.is_empty() && !s.starts_with(|c: char| c.is_ascii_digit()) && s.chars().all(|c| c.is_ascii_alphanumeric() || c == '_')
}

/// Changes the name and the variable in the shared file, making it if need be. Everything else in it stays.
pub fn save_shared(root: &Path, name: Option<&str>, variable: Option<&str>) -> Result<SharedConfig> {
    if variable.is_some_and(|v| !valid_variable(v)) {
        bail!("変数名に使えるのは半角の英数字と _ だけで、数字からは始められません");
    }
    change_shared(root, [("name", name.map(Into::into)), ("variable", variable.map(Into::into))])
}

/// The same for the light around models.
pub fn save_light(root: &Path, light: &ModelLight) -> Result<SharedConfig> {
    // By way of text, or 0.1 is written as 0.10000000149011612.
    let v = (*light != ModelLight::default()).then(|| serde_json::from_str(&serde_json::to_string(light)?)).transpose()?;
    change_shared(root, [("viewer_light", v)])
}

/// The same for what the ends of the names of textures mean. The first table is not written.
pub fn save_ends(root: &Path, rows: &[EndRow]) -> Result<SharedConfig> {
    if !crate::doubled(rows).is_empty() {
        bail!("同じ末尾が 2 つの行にあります");
    }
    let v = (rows != crate::first_table()).then(|| serde_json::to_value(rows)).transpose()?;
    change_shared(root, [("texture_ends", v)])
}

/// The same for the project of Unreal Engine.
pub fn save_ue_project(root: &Path, path: Option<&str>) -> Result<SharedConfig> {
    change_shared(root, [("ue_project", path.map(Into::into))])
}

fn change_shared<const N: usize>(root: &Path, what: [(&str, Option<serde_json::Value>); N]) -> Result<SharedConfig> {
    let file = root.join(SHARED);
    change_named(root, SHARED, OLD_SHARED, |all| {
        for (key, v) in what {
            match v {
                Some(v) => drop(all.insert(key.into(), v)),
                None => drop(all.remove(key)),
            }
        }
        Ok(())
    })?;
    Ok(read_json(&file)?.unwrap_or_default())
}

/// The same as `change_json` for the file `name` in `dir`. One with the old name gets the new one, unless it cannot be written.
pub fn change_named(dir: &Path, name: &str, old: &str, f: impl FnOnce(&mut serde_json::Map<String, serde_json::Value>) -> Result<()>) -> Result<()> {
    let (new, now) = (dir.join(name), named(dir, name, old));
    change_json(&now, f)?;
    if now != new {
        std::fs::rename(&now, &new).with_context(|| format!("保存しましたが、{} の名前を {name} に変えられません", now.display()))?;
    }
    Ok(())
}

/// Changes something in a file that others write, too, making it if need be. Everything else in it stays.
pub fn change_json(file: &Path, f: impl FnOnce(&mut serde_json::Map<String, serde_json::Value>) -> Result<()>) -> Result<()> {
    if std::fs::metadata(file).is_ok_and(|m| m.permissions().readonly()) {
        bail!("{} は読み取り専用です。バージョン管理で編集できるようにしてから、もう一度保存してください", file.display());
    }
    let mut all = read_json(file).context("ファイルが正しい形式ではないため、書き換えませんでした")?.unwrap_or_default();
    f(&mut all)?;
    write_json(file, &all).with_context(|| format!("{} に書き込めません", file.display()))
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum ViewMode {
    #[default]
    Tile,
    List,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum SortKey {
    #[default]
    Name,
    Modified,
    Size,
    Resolution,
    Triangles,
    Type,
}

/// Where a pane's search looks, or its filters, which know nothing of the project.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Scope {
    Folder,
    /// The folder and everything in it.
    Below,
    Project,
}

/// What one pane shows, and how.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct PanePref {
    pub view: ViewMode,
    pub tile_size: f32,
    /// Relative to the root.
    pub folder: String,
    pub sort: SortKey,
    pub descending: bool,
    /// Columns of the list; none for the usual ones.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub columns: Option<Vec<String>>,
    /// Those that the user has changed. They count together with `columns`.
    #[serde(skip_serializing_if = "BTreeMap::is_empty")]
    pub widths: BTreeMap<String, f32>,
    /// The pictures of a texture are one item.
    #[serde(skip_serializing_if = "Clone::clone")]
    pub sets: bool,
    /// Searches also look into sub-folders.
    pub deep: bool,
    /// Searches look through the whole project, whatever `deep` says.
    pub whole: bool,
    /// The filters of the pane count and show sub-folders, too. Not what a search does.
    #[serde(skip_serializing_if = "std::ops::Not::not")]
    pub below: bool,
}

impl PanePref {
    /// Of the search.
    pub fn scope(&self) -> Scope {
        match (self.whole, self.deep) {
            (true, _) => Scope::Project,
            (_, true) => Scope::Below,
            _ => Scope::Folder,
        }
    }

    pub fn set_scope(&mut self, s: Scope) {
        self.whole = s == Scope::Project;
        if s != Scope::Project {
            self.deep = s == Scope::Below;
        }
    }
}

impl Default for PanePref {
    fn default() -> Self {
        Self {
            view: ViewMode::Tile,
            tile_size: 108.0,
            folder: String::new(),
            sort: SortKey::Name,
            descending: false,
            columns: None,
            widths: BTreeMap::new(),
            sets: true,
            deep: true,
            whole: false,
            below: false,
        }
    }
}

#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct TabPref {
    /// One or two.
    pub panes: Vec<PanePref>,
    /// The pane being worked in.
    pub at: usize,
    /// One above the other instead of side by side.
    pub vertical: bool,
    /// Share of the first pane.
    pub ratio: f32,
    /// Stays left of the others, and open.
    #[serde(skip_serializing_if = "std::ops::Not::not")]
    pub pinned: bool,
}

/// Per-user, per-project view state (`pref/view.json`).
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Prefs {
    pub full_paths: bool,
    pub expanded: Vec<String>,
    pub tabs: Vec<TabPref>,
    pub tab: usize,
    /// Tab of the shelf. Only for versions before the shelf could be split.
    pub shelf: u64,
    /// The parts of the shelf from left to right, and the one used last.
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub shelves: Vec<ShelfPane>,
    pub shelf_part: usize,
    #[serde(skip_serializing_if = "is_first")]
    pub ue: UePref,
}

fn is_first(p: &UePref) -> bool {
    *p == UePref::default()
}

/// The tab with the materials of Unreal Engine.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct UePref {
    pub tile_size: f32,
    /// Seconds that taking them needed the last time.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub took: Option<f32>,
}

impl Default for UePref {
    fn default() -> Self {
        Self { tile_size: 108.0, took: None }
    }
}

/// One part of the shelf: what is open there. What is on the shelves is kept elsewhere.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct ShelfPane {
    /// Of the width, in relation to the others.
    pub share: f32,
    /// Numbers of shelves, from left to right.
    pub open: Vec<u64>,
    pub at: u64,
}

#[derive(Clone, Debug)]
pub struct Project {
    pub root: PathBuf,
    pub name: String,
    pub pref_dir: PathBuf,
    pub cache_dir: PathBuf,
    pub shared: SharedConfig,
    /// Names, and folders as paths, that the user leaves out of the catalog.
    pub exclude: Vec<String>,
    /// And a text file with more of them, as a path from the root or a whole one.
    pub exclude_file: Option<String>,
    /// Shows what Windows marks as hidden, a choice for all projects.
    pub hidden: bool,
}

/// Another window may be writing the same file at this moment. That takes no time, so it is worth waiting for.
fn patiently<T>(mut f: impl FnMut() -> std::io::Result<T>) -> std::io::Result<T> {
    const SHARING: i32 = 32;
    for _ in 0..40 {
        match f() {
            Err(e) if e.kind() == std::io::ErrorKind::PermissionDenied || e.raw_os_error() == Some(SHARING) => std::thread::sleep(Duration::from_millis(5)),
            r => return r,
        }
    }
    f()
}

/// Held from reading a file until it is written, so that no other window writes in between. Leaves nothing behind.
pub(crate) fn lock(p: &Path) -> Result<std::fs::File> {
    use std::os::windows::fs::OpenOptionsExt;
    const DELETE_ON_CLOSE: u32 = 0x0400_0000;
    crate::home::guard(p)?;
    std::fs::create_dir_all(p.parent().context("no parent")?)?;
    let file = p.with_extension("json.lock");
    let open = || std::fs::OpenOptions::new().write(true).create(true).share_mode(0).custom_flags(DELETE_ON_CLOSE).open(&file);
    let since = Instant::now();
    loop {
        match patiently(open) {
            Ok(f) => return Ok(f),
            Err(_) if since.elapsed() < Duration::from_secs(3) => {}
            Err(e) => return Err(e).with_context(|| format!("{} を書き込めません", p.display())),
        }
    }
}

pub(crate) fn read_json<T: DeserializeOwned>(p: &Path) -> Result<Option<T>> {
    match patiently(|| std::fs::read(p)) {
        // Editors on Windows like to add a BOM.
        Ok(b) => {
            let b = b.strip_prefix(b"\xef\xbb\xbf").unwrap_or(&b);
            Ok(Some(serde_json::from_slice(b).with_context(|| p.display().to_string())?))
        }
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ok(None),
        Err(e) => Err(e).with_context(|| p.display().to_string()),
    }
}

/// Write through a temp file so a crash cannot leave half a file.
pub(crate) fn write_json(p: &Path, v: &impl Serialize) -> Result<()> {
    crate::home::guard(p)?;
    std::fs::create_dir_all(p.parent().context("no parent")?)?;
    // Of its own for each writer: two in one file would leave a mix of both.
    static NEXT: AtomicU32 = AtomicU32::new(0);
    let tmp = p.with_extension(format!("json.{}-{}.tmp", std::process::id(), NEXT.fetch_add(1, Ordering::Relaxed)));
    let bytes = serde_json::to_vec_pretty(v)?;
    let write = || {
        let mut f = std::fs::File::create(&tmp)?;
        std::io::Write::write_all(&mut f, &bytes)?;
        // On disk before it replaces the old file, or a power cut could leave an empty one.
        f.sync_all()?;
        drop(f);
        patiently(|| std::fs::rename(&tmp, p))
    };
    let r = write();
    if r.is_err() {
        let _ = std::fs::remove_file(&tmp);
    }
    Ok(r?)
}

/// The folder of personal settings that hold for all projects.
pub fn config_dir() -> Result<PathBuf> {
    Ok(data_roots()?.0)
}

/// A personal setting that holds for all projects.
pub fn load_config<T: DeserializeOwned>(name: &str) -> Result<Option<T>> {
    read_json(&data_roots()?.0.join(name))
}

/// Writes what was changed since `base`, and keeps what another window has written in the meantime. Both `v` and
/// `base` are what the file holds then.
pub fn save_config<T: Serialize + DeserializeOwned>(name: &str, v: &mut T, base: &mut Base) -> Result<()> {
    let file = data_roots()?.0.join(name);
    let _lock = lock(&file)?;
    let mine = serde_json::to_value(&*v)?;
    // One that cannot be read is replaced, as it always was.
    if let Some(now) = read_json::<Value>(&file).ok().flatten().filter(|now| *now != base.0) {
        if let Ok(both) = serde_json::from_value(merge(&base.0, mine, now)) {
            *v = both;
        }
    }
    write_json(&file, v)?;
    base.0 = serde_json::to_value(&*v)?;
    Ok(())
}

/// A setting as it was in the file when it was last read or written.
#[derive(Clone, Debug, Default)]
pub struct Base(Value);

/// It says nothing about what the setting is.
impl PartialEq for Base {
    fn eq(&self, _: &Self) -> bool {
        true
    }
}

impl Base {
    pub fn of(v: &impl Serialize) -> Self {
        Self(serde_json::to_value(v).unwrap_or_default())
    }

    /// Whether the file says something else now.
    pub fn is_old<T: Serialize + DeserializeOwned>(&self, name: &str) -> bool {
        load_config::<T>(name).ok().flatten().is_some_and(|v| Self::of(&v).0 != self.0)
    }
}

/// `mine` where it differs from `base`, or else `now`. Lists are taken as a whole.
fn merge(base: &Value, mine: Value, now: Value) -> Value {
    if mine == *base {
        return now;
    }
    match (mine, now) {
        (Value::Object(mut mine), Value::Object(mut now)) => {
            let keys: std::collections::BTreeSet<String> = mine.keys().chain(now.keys()).cloned().collect();
            let v = keys.into_iter().filter_map(|k| {
                let was = base.get(&k);
                let v = match (mine.remove(&k), now.remove(&k)) {
                    (Some(m), Some(n)) => merge(was.unwrap_or(&Value::Null), m, n),
                    (Some(m), None) if was != Some(&m) => m,
                    (None, Some(n)) if was.is_none() => n,
                    _ => return None,
                };
                Some((k, v))
            });
            Value::Object(v.collect())
        }
        (mine, _) => mine,
    }
}

/// Whether a path in the form the app uses lies outside of the project: `D:/a`, or `//server/share/a`.
/// No name within a project can look like that.
pub fn outside(rel: &str) -> bool {
    matches!(rel.as_bytes(), [a, b':', ..] if a.is_ascii_alphabetic()) || rel.starts_with("//")
}

/// The one way in which the folder of a project is written.
pub(crate) fn canonical(root: &Path) -> Result<PathBuf> {
    let canon = std::fs::canonicalize(root).with_context(|| format!("{} を開けません", root.display()))?;
    if !canon.is_dir() {
        bail!("{} はフォルダではありません", root.display());
    }
    let s = canon.to_string_lossy();
    Ok(match s.strip_prefix(r"\\?\UNC\") {
        Some(unc) => PathBuf::from(format!(r"\\{unc}")),
        None => PathBuf::from(s.strip_prefix(r"\\?\").unwrap_or(&s)),
    })
}

fn plain_name(root: &Path) -> String {
    match root.file_name() {
        Some(n) => n.to_string_lossy().into_owned(),
        None => root.to_string_lossy().chars().filter(|c| c.is_alphanumeric()).collect(),
    }
}

/// Name of its folders among those of all projects. It comes from the path: two checkouts of one project must not
/// share a cache.
pub(crate) fn key_of(root: &Path) -> String {
    format!("{}_{}", plain_name(root), mark(root))
}

impl Project {
    pub fn open_in(root: &Path, roaming: &Path, local: &Path) -> Result<Self> {
        let root = canonical(root)?;
        let shared: SharedConfig = read_json(&shared_file(&root))?.unwrap_or_default();
        let (folder, key) = (plain_name(&root), key_of(&root));
        let excluded = read_json::<crate::Excluded>(&roaming.join(&key).join("pref").join("excluded.json")).ok().flatten().unwrap_or_default();
        let p = Self {
            name: shared.name.clone().filter(|n| !n.trim().is_empty()).unwrap_or(folder),
            hidden: false,
            exclude: excluded.names,
            exclude_file: excluded.file,
            pref_dir: roaming.join(&key).join("pref"),
            cache_dir: local.join(&key).join("cache"),
            root,
            shared,
        };
        std::fs::create_dir_all(p.cache_dir.join("thumbs"))?;
        crate::home::write_place(&p.cache_dir, &p.root);
        Ok(p)
    }

    /// Unreadable preferences fall back to defaults rather than blocking the project.
    pub fn load_prefs(&self) -> Prefs {
        let file = self.pref_dir.join("view.json");
        let mut p: Prefs = read_json(&file).ok().flatten().unwrap_or_default();
        if p.tabs.is_empty() {
            // Written before there were tabs: the pane's values are at the top level.
            let one: PanePref = read_json(&file).ok().flatten().unwrap_or_default();
            p.tabs = vec![TabPref { panes: vec![one], ratio: 0.5, ..Default::default() }];
        }
        for t in &mut p.tabs {
            t.ratio = if t.ratio.is_finite() { t.ratio.clamp(0.1, 0.9) } else { 0.5 };
            for v in &mut t.panes {
                v.tile_size = if v.tile_size.is_finite() { v.tile_size.clamp(96.0, 180.0) } else { 108.0 };
            }
        }
        p
    }

    pub fn save_prefs(&self, p: &Prefs) -> Result<()> {
        write_json(&self.pref_dir.join("view.json"), p)
    }

    /// Name of its folders among those of all projects.
    pub fn key(&self) -> String {
        self.cache_dir.parent().and_then(|d| d.file_name()).unwrap_or_default().to_string_lossy().into_owned()
    }

    pub fn thumb_path(&self, key: u64) -> PathBuf {
        self.cache_dir.join("thumbs").join(format!("{:02x}", key >> 56)).join(format!("{key:016x}.jpg"))
    }

    /// The picture of a file outside of the project, with a note of its properties beside it.
    pub fn outside_thumb(&self, key: u64) -> PathBuf {
        self.cache_dir.join("outside").join(format!("{:02x}", key >> 56)).join(format!("{key:016x}.jpg"))
    }

    pub fn thumb_of(&self, e: &crate::Entry) -> PathBuf {
        if outside(&e.rel) { self.outside_thumb(e.key) } else { self.thumb_path(e.key) }
    }

    pub fn abs(&self, rel: &str) -> PathBuf {
        match rel {
            "" => self.root.clone(),
            // `D:` alone would mean the current folder of that drive.
            r if r.ends_with(':') => PathBuf::from(format!("{r}\\")),
            // Paths outside of the project replace the root here.
            r => self.root.join(r.replace('/', "\\")),
        }
    }

    /// The other way round: relative to the root, or as `outside` tells.
    pub fn rel(&self, p: &Path) -> String {
        let p = p.strip_prefix(&self.root).unwrap_or(p).to_string_lossy();
        p.trim_start_matches(r"\\?\").replace('\\', "/").trim_end_matches('/').to_string()
    }

    /// Text shown and copied for an entry: `/Assets/a.png` or the full Windows path.
    pub fn display_path(&self, rel: &str, full: bool) -> String {
        if full || outside(rel) { self.abs(rel).to_string_lossy().into_owned() } else { format!("/{rel}") }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
pub struct SavedWindow {
    pub x: f32,
    pub y: f32,
    pub width: f32,
    pub height: f32,
    pub maximized: bool,
}

/// How the window is arranged, for all projects (`%APPDATA%\\Loom\\layout.json`).
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Layout {
    pub side: f32,
    pub details: f32,
    pub details_open: bool,
    /// Folded sections of the side bar.
    pub closed: Vec<String>,
    /// Sections of the side bar in their order; ones that are not named come last.
    pub order: Vec<String>,
    pub hidden: Vec<String>,
    pub shelf_open: bool,
    pub window: Option<SavedWindow>,
    /// The window of a model.
    pub model: Option<SavedWindow>,
    /// The window in which channels are packed.
    pub pack: Option<SavedWindow>,
    /// What the surface of models looks like there: `materials`, `slots` or `colors`.
    pub paint: Option<String>,
    /// Whether there is something beside the picture, and which tab: `details`, `view` or `light`.
    pub model_panel: bool,
    pub model_tab: Option<String>,
    /// Whether animations begin again after their end, how fast they run, and whether bones are drawn.
    pub loops: bool,
    pub speed: f32,
    pub bones: bool,
}

impl Default for Layout {
    fn default() -> Self {
        Self { side: 220.0, details: 316.0, details_open: true, closed: vec![], order: vec![], hidden: vec![], shelf_open: true, window: None, model: None, pack: None, paint: None, model_panel: true, model_tab: None, loops: true, speed: 1.0, bones: false }
    }
}

impl Layout {
    fn file() -> Result<PathBuf> {
        Ok(data_roots()?.0.join("layout.json"))
    }

    /// Values from a damaged or hand-edited file are brought back into range.
    pub fn load() -> Self {
        let mut l: Self = Self::file().and_then(|f| read_json(&f)).ok().flatten().unwrap_or_default();
        let d = Self::default();
        l.side = if l.side.is_finite() { l.side.clamp(160.0, 360.0) } else { d.side };
        l.details = if l.details.is_finite() { l.details.clamp(240.0, 520.0) } else { d.details };
        l.speed = if [0.25, 0.5, 2.0].contains(&l.speed) { l.speed } else { d.speed };
        let sane = |w: &SavedWindow| [w.x, w.y, w.width, w.height].iter().all(|v| v.is_finite()) && w.width >= 300.0 && w.height >= 200.0;
        (l.window, l.model, l.pack) = (l.window.filter(sane), l.model.filter(sane), l.pack.filter(sane));
        l
    }

    pub fn save(&self) -> Result<()> {
        write_json(&Self::file()?, self)
    }
}

/// Recently opened roots, newest first (`%APPDATA%\Loom\recent.json`).
#[derive(Clone, Debug, Default, Serialize, Deserialize)]
pub struct Recent {
    pub roots: Vec<PathBuf>,
}

impl Recent {
    fn file() -> Result<PathBuf> {
        Ok(data_roots()?.0.join("recent.json"))
    }
    pub fn load() -> Self {
        Self::file().and_then(|f| read_json(&f)).ok().flatten().unwrap_or_default()
    }

    /// Whether another window has changed the list since.
    pub fn news(&self) -> Option<Self> {
        Self::file().and_then(|f| read_json::<Self>(&f)).ok().flatten().filter(|n| n.roots != self.roots)
    }

    /// Changes the list as it is in the file now: other windows write it, too.
    fn change<R>(&mut self, f: impl FnOnce(&mut Vec<PathBuf>) -> Option<R>) -> Result<Option<R>> {
        let file = Self::file()?;
        let _lock = lock(&file)?;
        // One that cannot be read is replaced by what is known here.
        if let Ok(now) = read_json::<Self>(&file) {
            self.roots = now.unwrap_or_default().roots;
        }
        let mut v = self.roots.clone();
        let Some(r) = f(&mut v) else { return Ok(None) };
        write_json(&file, &Self { roots: v.clone() })?;
        self.roots = v;
        Ok(Some(r))
    }

    pub fn push(&mut self, root: &Path) -> Result<()> {
        self.push_from(root, None)
    }

    /// Also takes the place of the one that it was before.
    pub fn push_from(&mut self, root: &Path, old: Option<&Path>) -> Result<()> {
        self.change(|v| {
            v.retain(|r| r != root && Some(r.as_path()) != old);
            v.insert(0, root.to_path_buf());
            Some(())
        })?;
        Ok(())
    }

    /// Takes a project out of the list and nothing else. Returns its place, if it was there.
    pub fn remove(&mut self, root: &Path) -> Result<Option<usize>> {
        let at = self.change(|v| {
            let at = v.iter().position(|r| r == root)?;
            v.remove(at);
            Some(at)
        })?;
        if at.is_some() {
            // Its cache may be older than the note in it.
            crate::home::note_place(&base_roots()?.1, root);
        }
        Ok(at)
    }

    /// Back to where it was.
    pub fn restore(&mut self, root: &Path, at: usize) -> Result<()> {
        self.change(|v| (!v.iter().any(|r| r == root)).then(|| v.insert(at.min(v.len()), root.to_path_buf())))?;
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_list_of_projects() {
        let d = tempfile::tempdir().unwrap();
        use_data_dir(d.path());
        let p = |i: usize| PathBuf::from(format!("X:/P{i}"));
        // Written by an older version.
        std::fs::create_dir_all(d.path().join("Roaming")).unwrap();
        std::fs::write(d.path().join("Roaming/recent.json"), r#"{"roots":["X:/P0"]}"#).unwrap();
        let (mut a, mut b) = (Recent::load(), Recent::load());
        (1..15).for_each(|i| a.push(&p(i)).unwrap());
        assert_eq!((a.roots.len(), &a.roots[0], &a.roots[14]), (15, &p(14), &p(0)));
        // Two windows: neither brings back what the other took out, nor loses what it added.
        assert_eq!(b.news().unwrap().roots, a.roots);
        assert_eq!(a.remove(&p(12)).unwrap(), Some(2));
        b.push(&p(20)).unwrap();
        assert!(!b.roots.contains(&p(12)) && b.roots.len() == 15);
        assert_eq!((b.remove(&p(12)).unwrap(), b.remove(&p(13)).unwrap()), (None, Some(2)));
        b.restore(&p(13), 2).unwrap();
        b.restore(&p(13), 0).unwrap();
        a.restore(&p(99), 99).unwrap();
        assert_eq!((&a.roots[..3], a.roots.last()), (&[p(20), p(14), p(13)][..], Some(&p(99))));
        assert_eq!(Recent::load().roots, a.roots);
        // Damaged: what is known here stays.
        std::fs::write(d.path().join("Roaming/recent.json"), "{ broken").unwrap();
        assert!(a.news().is_none());
        a.push(&p(1)).unwrap();
        assert_eq!((Recent::load().roots.len(), &a.roots[0]), (16, &p(1)));
    }

    #[test]
    fn light_in_the_shared_file() {
        let d = tempfile::tempdir().unwrap();
        let f = d.path().join(SHARED);
        std::fs::write(&f, r#"{"name":"P","mine":{"a":[1,2]},"viewer_light":{"image":"T/s.hdr","turn":1e9,"brightness":"no"}}"#).unwrap();
        let read = || read_json::<SharedConfig>(&f).unwrap().unwrap();
        // Something is wrong with it: the rest counts all the same.
        assert_eq!((read().name.as_deref(), read().viewer_light), (Some("P"), None));
        let l = ModelLight { image: Some("T/s.hdr".into()), turn: 90.5, brightness: -1.5, background: true };
        assert_eq!(save_light(d.path(), &l).unwrap().viewer_light, Some(l.clone()));
        // Each keeps what the other wrote, and what neither knows.
        assert_eq!(save_shared(d.path(), Some("Q"), None).unwrap().viewer_light, Some(l));
        assert!(std::fs::read_to_string(&f).unwrap().contains("\"mine\""));
        assert_eq!(save_light(d.path(), &ModelLight::default()).unwrap().viewer_light, None);
        assert!(!std::fs::read_to_string(&f).unwrap().contains("viewer_light") && read().name.as_deref() == Some("Q"));
        std::fs::write(&f, r#"{"viewer_light":{"turn":-20,"brightness":99,"image":"","new":1}}"#).unwrap();
        assert_eq!(read().viewer_light, Some(ModelLight { brightness: 4.0, ..Default::default() }));
    }

    #[test]
    fn a_shared_file_with_the_old_name() {
        let d = tempfile::tempdir().unwrap();
        let (new, old) = (d.path().join(SHARED), d.path().join(OLD_SHARED));
        std::fs::write(&old, r#"{"name":"P","mine":1}"#).unwrap();
        assert_eq!((name_at(d.path()).as_deref(), shared_file(d.path())), (Some("P"), old.clone()));
        // What cannot be written keeps its name, too.
        let lock = |on| {
            let mut p = std::fs::metadata(&old).unwrap().permissions();
            p.set_readonly(on);
            std::fs::set_permissions(&old, p).unwrap();
        };
        lock(true);
        assert!(save_shared(d.path(), Some("Q"), None).is_err() && !new.exists());
        lock(false);
        assert_eq!(save_shared(d.path(), Some("Q"), None).unwrap().name.as_deref(), Some("Q"));
        assert!(!old.exists() && std::fs::read_to_string(&new).unwrap().contains("\"mine\""));
        // Both: the new one counts, and the other is left alone.
        std::fs::write(&old, r#"{"name":"Old"}"#).unwrap();
        save_shared(d.path(), Some("R"), None).unwrap();
        assert_eq!((name_at(d.path()).as_deref(), std::fs::read_to_string(&old).unwrap().as_str()), (Some("R"), r#"{"name":"Old"}"#));
    }

    #[test]
    fn ends_of_names_in_the_shared_file() {
        let d = tempfile::tempdir().unwrap();
        let f = d.path().join(SHARED);
        std::fs::write(&f, r#"{"name":"P","mine":1,"texture_ends":[{"ends":["mra","_MRA",""],"channels":["metallic","roughness","soon","nothing"]},{"ends":[]}]}"#).unwrap();
        let read = || read_json::<SharedConfig>(&f).unwrap().unwrap();
        let rows = read().texture_ends.unwrap();
        assert_eq!((rows.len(), rows[0].ends.join(" "), rows[0].channels[2]), (1, "_mra".into(), crate::Holds::Nothing));
        assert_eq!(save_ends(d.path(), &rows).unwrap().texture_ends, Some(rows.clone()));
        assert!(save_ends(d.path(), &[rows.clone(), rows].concat()).is_err());
        let s = save_ends(d.path(), &crate::first_table()).unwrap();
        assert_eq!((s.texture_ends, s.name.as_deref()), (None, Some("P")));
        assert!(std::fs::read_to_string(&f).unwrap().contains("\"mine\""));
        std::fs::write(&f, r#"{"name":"P","texture_ends":7}"#).unwrap();
        assert_eq!((read().texture_ends, read().name.as_deref()), (None, Some("P")));
    }

    #[test]
    fn the_shared_file_keeps_what_others_wrote() {
        let d = tempfile::tempdir().unwrap();
        let f = d.path().join(SHARED);
        assert!(save_shared(d.path(), None, Some("1A")).is_err() && save_shared(d.path(), None, Some("Ａ")).is_err() && !f.exists());
        assert_eq!(save_shared(d.path(), None, Some("TEST_PROJ")).unwrap().variable.as_deref(), Some("TEST_PROJ"));
        std::fs::write(&f, r#"{"zeta": [1], "name": "Old", "ignore": ["bak"], "alpha": {"b": 1, "a": 2}}"#).unwrap();
        let s = save_shared(d.path(), Some("New"), Some("P")).unwrap();
        assert_eq!((s.name.as_deref(), s.ignore.len(), s.variable.as_deref()), (Some("New"), 1, Some("P")));
        let text = std::fs::read_to_string(&f).unwrap();
        assert!(text.find("zeta").unwrap() < text.find("name").unwrap() && text.find("\"b\"").unwrap() < text.find("\"a\"").unwrap());
        // Not writable, or not what it should be: left alone.
        std::fs::write(&f, "{ broken").unwrap();
        assert!(save_shared(d.path(), None, None).is_err() && save_light(d.path(), &ModelLight::default()).is_err());
        assert_eq!(std::fs::read_to_string(&f).unwrap(), "{ broken");
        std::fs::write(&f, "{}").unwrap();
        let mut p = std::fs::metadata(&f).unwrap().permissions();
        p.set_readonly(true);
        std::fs::set_permissions(&f, p.clone()).unwrap();
        assert!(save_shared(d.path(), None, Some("P")).unwrap_err().to_string().contains("読み取り専用"));
        assert_eq!(std::fs::read_to_string(&f).unwrap(), "{}");
        #[allow(clippy::permissions_set_readonly_false)]
        p.set_readonly(false);
        std::fs::set_permissions(&f, p).unwrap();
    }

    #[test]
    fn paths_outside_of_the_project() {
        let d = tempfile::tempdir().unwrap();
        let p = Project::open_in(d.path(), &d.path().join("r"), &d.path().join("l")).unwrap();
        for (rel, abs) in [("D:/a/b.png", r"D:\a\b.png"), ("G:", r"G:\"), ("//srv/share/x", r"\\srv\share\x")] {
            assert!(outside(rel));
            assert_eq!((p.abs(rel), p.rel(Path::new(abs)), p.display_path(rel, false)), (PathBuf::from(abs), rel.to_string(), abs.to_string()));
        }
        assert_eq!(p.rel(&p.root.join("a").join("b")), "a/b");
        assert!(!outside("a/b") && !outside("") && !outside("::1"));
    }

    #[test]
    fn settings_from_before_tabs_become_one_tab() {
        let d = tempfile::tempdir().unwrap();
        let p = Project::open_in(d.path(), &d.path().join("r"), &d.path().join("l")).unwrap();
        std::fs::create_dir_all(&p.pref_dir).unwrap();
        std::fs::write(p.pref_dir.join("view.json"), r#"{"view":"list","tile_size":999,"full_paths":true,"folder":"a/b","expanded":["a"]}"#).unwrap();
        let old = p.load_prefs();
        assert!(old.full_paths && old.expanded == ["a"] && old.tabs.len() == 1);
        let v = &old.tabs[0].panes[0];
        assert!(v.view == ViewMode::List && v.tile_size == 180.0 && v.folder == "a/b" && v.deep);
        p.save_prefs(&old).unwrap();
        assert_eq!(p.load_prefs(), old);
    }

    #[test]
    fn changes_of_two_windows() {
        use serde_json::json;
        let base = json!({"a": 1, "b": {"x": [1], "y": [2]}, "gone": 1, "off": 1});
        let mine = json!({"a": 2, "b": {"x": [1], "y": [2, 3]}, "gone": 1, "new": 5});
        let now = json!({"a": 1, "b": {"x": [], "y": [2]}, "off": 1, "other": 6});
        assert_eq!(merge(&base, mine.clone(), now.clone()), json!({"a": 2, "b": {"x": [], "y": [2, 3]}, "new": 5, "other": 6}));
        assert_eq!(merge(&base, base.clone(), now.clone()), now);
        assert_eq!(merge(&base, mine.clone(), base.clone()), mine);
    }

    /// Nothing is lost when both read, change and write.
    #[test]
    fn one_after_the_other() {
        let d = tempfile::tempdir().unwrap();
        let f = d.path().join("x.json");
        std::thread::scope(|s| for n in 0..4 {
            let f = &f;
            s.spawn(move || for i in 0..25 {
                let _l = lock(f).unwrap();
                let mut v: Vec<i32> = read_json(f).unwrap().unwrap_or_default();
                v.push(n * 100 + i);
                write_json(f, &v).unwrap();
            });
        });
        assert_eq!(read_json::<Vec<i32>>(&f).unwrap().unwrap().len(), 100);
        assert_eq!(std::fs::read_dir(d.path()).unwrap().count(), 1);
    }

    /// Two windows of the app, or two tests.
    #[test]
    fn written_and_read_at_once() {
        let d = tempfile::tempdir().unwrap();
        let f = d.path().join("x.json");
        write_json(&f, &vec![0; 2000]).unwrap();
        let bad: Vec<String> = std::thread::scope(|s| {
            let v: Vec<_> = (0..4).map(|n| {
                let f = &f;
                s.spawn(move || (0..60).filter_map(|i| {
                    let w = write_json(f, &vec![n; 2000 + i]).err().map(|e| format!("write: {e:#}"));
                    let r = read_json::<Vec<i32>>(f).map(|v| v.unwrap()).map_or_else(|e| Some(format!("read: {e:#}")), |v| v.iter().any(|x| *x != v[0]).then(|| "mixed".into()));
                    w.or(r)
                }).collect::<Vec<_>>())
            }).collect();
            v.into_iter().flat_map(|t| t.join().unwrap()).collect()
        });
        assert!(bad.is_empty(), "{} of 240, such as {:?}", bad.len(), bad.iter().collect::<std::collections::BTreeSet<_>>());
        assert_eq!(std::fs::read_dir(d.path()).unwrap().count(), 1);
    }
}
