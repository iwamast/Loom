use anyhow::{Context, Result, bail};
use serde::{Deserialize, Serialize, de::DeserializeOwned};
use std::path::{Path, PathBuf};

/// (roaming, local) base folders. `CLIOTHECA_DATA_DIR` redirects both, for tests.
pub fn data_roots() -> Result<(PathBuf, PathBuf)> {
    if let Some(d) = std::env::var_os("CLIOTHECA_DATA_DIR") {
        let d = PathBuf::from(d);
        return Ok((d.join("Roaming"), d.join("Local")));
    }
    let get = |k: &str| {
        std::env::var_os(k).map(|p| PathBuf::from(p).join("Cliotheca")).with_context(|| format!("{k} is not set"))
    };
    Ok((get("APPDATA")?, get("LOCALAPPDATA")?))
}

/// Optional, team-shared settings at `<root>/cliotheca.project.json`. Read only: never created for the user.
#[derive(Clone, Debug, Default, Serialize, Deserialize)]
#[serde(default)]
pub struct SharedConfig {
    /// Display name; the root folder's name when absent.
    pub name: Option<String>,
    /// File or folder names to leave out of the catalog, in addition to the built-in ones.
    pub ignore: Vec<String>,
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

/// Per-user, per-project view state (`pref/view.json`).
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Prefs {
    pub view: ViewMode,
    pub tile_size: f32,
    pub full_paths: bool,
    /// Last opened folder, relative to the root.
    pub folder: String,
    pub expanded: Vec<String>,
    pub sort: SortKey,
    pub descending: bool,
    /// Searches also look into sub-folders.
    pub deep: bool,
}

impl Default for Prefs {
    fn default() -> Self {
        Self {
            view: ViewMode::Tile,
            tile_size: 108.0,
            full_paths: false,
            folder: String::new(),
            expanded: vec![],
            sort: SortKey::Name,
            descending: false,
            deep: true,
        }
    }
}

#[derive(Clone, Debug)]
pub struct Project {
    pub root: PathBuf,
    pub name: String,
    pub pref_dir: PathBuf,
    pub cache_dir: PathBuf,
    pub shared: SharedConfig,
}

pub(crate) fn read_json<T: DeserializeOwned>(p: &Path) -> Result<Option<T>> {
    match std::fs::read(p) {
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
    std::fs::create_dir_all(p.parent().context("no parent")?)?;
    let tmp = p.with_extension("json.tmp");
    let mut f = std::fs::File::create(&tmp)?;
    std::io::Write::write_all(&mut f, &serde_json::to_vec_pretty(v)?)?;
    // On disk before it replaces the old file, or a power cut could leave an empty one.
    f.sync_all()?;
    drop(f);
    std::fs::rename(&tmp, p)?;
    Ok(())
}

impl Project {
    pub fn open(root: &Path) -> Result<Self> {
        let (roaming, local) = data_roots()?;
        Self::open_in(root, &roaming, &local)
    }

    pub fn open_in(root: &Path, roaming: &Path, local: &Path) -> Result<Self> {
        let canon = std::fs::canonicalize(root).with_context(|| format!("{} を開けません", root.display()))?;
        if !canon.is_dir() {
            bail!("{} はフォルダではありません", root.display());
        }
        let s = canon.to_string_lossy();
        let root = match s.strip_prefix(r"\\?\UNC\") {
            Some(unc) => PathBuf::from(format!(r"\\{unc}")),
            None => PathBuf::from(s.strip_prefix(r"\\?\").unwrap_or(&s)),
        };
        let shared: SharedConfig = read_json(&root.join("cliotheca.project.json"))?.unwrap_or_default();
        let folder = match root.file_name() {
            Some(n) => n.to_string_lossy().into_owned(),
            None => root.to_string_lossy().chars().filter(|c| c.is_alphanumeric()).collect(),
        };
        // The ID comes from the path: two checkouts of one project must not share a cache.
        let id = crate::fnv1a(&[root.to_string_lossy().to_lowercase().as_bytes()]) as u32;
        let key = format!("{folder}_{id:08x}");
        let p = Self {
            name: shared.name.clone().filter(|n| !n.trim().is_empty()).unwrap_or(folder),
            pref_dir: roaming.join(&key).join("pref"),
            cache_dir: local.join(&key).join("cache"),
            root,
            shared,
        };
        std::fs::create_dir_all(p.cache_dir.join("thumbs"))?;
        Ok(p)
    }

    /// Unreadable preferences fall back to defaults rather than blocking the project.
    pub fn load_prefs(&self) -> Prefs {
        let mut p: Prefs = read_json(&self.pref_dir.join("view.json")).ok().flatten().unwrap_or_default();
        p.tile_size = if p.tile_size.is_finite() { p.tile_size.clamp(96.0, 180.0) } else { 108.0 };
        p
    }

    pub fn save_prefs(&self, p: &Prefs) -> Result<()> {
        write_json(&self.pref_dir.join("view.json"), p)
    }

    pub fn thumb_path(&self, key: u64) -> PathBuf {
        self.cache_dir.join("thumbs").join(format!("{:02x}", key >> 56)).join(format!("{key:016x}.jpg"))
    }

    pub fn abs(&self, rel: &str) -> PathBuf {
        if rel.is_empty() { self.root.clone() } else { self.root.join(rel.replace('/', "\\")) }
    }

    /// Text shown and copied for an entry: `/Assets/a.png` or the full Windows path.
    pub fn display_path(&self, rel: &str, full: bool) -> String {
        if full { self.abs(rel).to_string_lossy().into_owned() } else { format!("/{rel}") }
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

/// How the window is arranged, for all projects (`%APPDATA%\\Cliotheca\\layout.json`).
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Layout {
    pub side: f32,
    pub details: f32,
    pub details_open: bool,
    pub filters_open: bool,
    /// Folded sections of the side bar.
    pub closed: Vec<String>,
    pub window: Option<SavedWindow>,
}

impl Default for Layout {
    fn default() -> Self {
        Self { side: 220.0, details: 316.0, details_open: true, filters_open: false, closed: vec![], window: None }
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
        l.window = l.window.filter(|w| [w.x, w.y, w.width, w.height].iter().all(|v| v.is_finite()) && w.width >= 300.0 && w.height >= 200.0);
        l
    }

    pub fn save(&self) -> Result<()> {
        write_json(&Self::file()?, self)
    }
}

/// Recently opened roots, newest first (`%APPDATA%\Cliotheca\recent.json`).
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
    pub fn push(&mut self, root: &Path) -> Result<()> {
        self.roots.retain(|r| r != root);
        self.roots.insert(0, root.to_path_buf());
        self.roots.truncate(10);
        write_json(&Self::file()?, self)
    }
}
