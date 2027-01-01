//! Materials that were taken from Unreal Engine: what is read, what the user chose, and running the scripts in
//! `tools/ue_to_maya`, which do the work. Nothing about drawing.
//!
//! The list is read by Maya and Arkitekt, too. Only the scripts write it; what is chosen here goes into the settings
//! beside the `.uproject`.
use anyhow::{Context, Result, bail};
use loom_thumbnailer::looks::{Coat, Looks};
use serde::Deserialize;
use serde::de::IgnoredAny;
use std::collections::{BTreeMap, BTreeSet, HashMap};
use std::io::Read;
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::SystemTime;

pub const SETTINGS: &str = "loom_materials.json";
/// What it and the folder for the lists were called until the end of 2026. The scripts rename the folder.
const OLD_SETTINGS: &str = "cliotheca_materials.json";
const OLD_DIR: &str = "Cliotheca";
const VERSION: u64 = 1;

/// What the base colour can be, as far as the material really uses it.
#[derive(Clone, Debug, Default, PartialEq, Deserialize)]
#[serde(default)]
pub struct Choice {
    /// None for a texture that is no parameter.
    pub parameter: Option<String>,
    pub texture: Option<String>,
    /// Linear, as Unreal has it.
    pub color: Option<[f32; 4]>,
    /// Only one of its channels is used.
    pub mask: bool,
    /// Taken unless the user says otherwise.
    pub initial: bool,
    source: Option<String>,
    png: Option<String>,
    /// The picture, if it is on this computer.
    #[serde(skip)]
    pub file: Option<PathBuf>,
    /// When that was changed.
    #[serde(skip)]
    made: u64,
}

impl Choice {
    /// How the settings call it.
    pub fn key(&self) -> (&'static str, &str) {
        let kind = if self.texture.is_some() { "texture" } else { "color" };
        (kind, self.parameter.as_deref().or(self.texture.as_deref()).unwrap_or(""))
    }

    fn coat(&self) -> Option<Coat> {
        // The stand-ins of Unreal itself say that nothing was chosen, as on a material that came in with a mesh.
        if self.texture.as_ref().is_some_and(|t| ["/Engine/", "/InterchangeAssets/"].iter().any(|p| t.starts_with(p))) {
            return None;
        }
        match (&self.file, self.color) {
            (Some(p), _) => Some(Coat::Picture(p.clone(), self.made)),
            (None, Some(c)) if self.texture.is_none() => Some(Coat::Color([16, 8, 0].map(|n| (screen(c) >> n) as u8))),
            _ => None,
        }
    }

    pub fn name(&self) -> String {
        if let Some(c) = self.color.filter(|_| self.texture.is_none()) {
            return format!("#{:06x}", screen(c));
        }
        // Pictures that came out of Unreal have long names of their own.
        let from = self.source.as_deref().or(self.texture.as_deref()).unwrap_or("");
        let last = from.rsplit(['/', '\\']).next().unwrap_or(from);
        if self.source.is_some() { last.into() } else { last.split('.').next().unwrap_or(last).into() }
    }
}

/// Unreal's colours are linear; the screen's are not. What is brighter than white is white.
pub fn screen(c: [f32; 4]) -> u32 {
    c[..3].iter().fold(0, |all, v| {
        let v = if v.is_finite() { v.clamp(0.0, 1.0) } else { 0.0 };
        let v = if v <= 0.003_130_8 { v * 12.92 } else { 1.055 * v.powf(1.0 / 2.4) - 0.055 };
        all << 8 | (v * 255.0).round() as u32
    })
}

#[derive(Clone, Copy, PartialEq, Debug)]
pub enum State {
    Texture,
    Solid,
    /// There is a texture, but no picture of it here.
    Lost,
    None,
}

#[derive(Clone, Debug)]
pub struct Material {
    pub path: String,
    pub name: String,
    pub parent: String,
    pub choices: Vec<Choice>,
    /// What the scripts took, if it is none of the choices: a guess by name, or a rule for the parent.
    pub other: Option<Choice>,
    /// The choice of the user, and whether it names something that is not used any more.
    pub picked: Option<usize>,
    pub stale: bool,
}

impl Material {
    pub fn folder(&self) -> &str {
        self.path.rsplit_once('/').map_or("", |p| p.0)
    }

    /// Without what the user chose.
    pub fn auto(&self) -> Option<&Choice> {
        self.choices.iter().find(|c| c.initial).or(self.other.as_ref())
    }

    pub fn now(&self) -> Option<&Choice> {
        self.picked.and_then(|i| self.choices.get(i)).or_else(|| self.auto())
    }

    pub fn state(&self) -> State {
        match self.now() {
            Some(c) if c.texture.is_none() => State::Solid,
            Some(c) if c.file.is_some() => State::Texture,
            Some(_) => State::Lost,
            None => State::None,
        }
    }

    /// How many are mixed with each other: textures, or colours where there is no texture. One texture that is only
    /// tinted is not mixed.
    pub fn mixed(&self) -> Option<usize> {
        let n = |texture: bool| self.choices.iter().filter(|c| !c.mask && c.texture.is_some() == texture).count();
        let n = if n(true) > 0 { n(true) } else { n(false) };
        (n > 1).then_some(n)
    }

    fn choose(&mut self, rule: Option<&(String, String)>) {
        self.picked = rule.and_then(|(kind, name)| self.choices.iter().position(|c| c.key() == (kind, name)));
        self.stale = rule.is_some() && self.picked.is_none();
    }
}

#[derive(Default, Deserialize)]
#[serde(default)]
struct Source {
    first: Option<String>,
}

#[derive(Default, Deserialize)]
#[serde(default)]
struct Entry {
    path: String,
    name: String,
    parent: String,
    textures: HashMap<String, String>,
    source_info: HashMap<String, Source>,
    texture_files: HashMap<String, String>,
    base_color: Option<[f32; 4]>,
    base_color_by: String,
    base_color_options: Vec<Choice>,
}

#[derive(Clone, Debug, Default, Deserialize)]
#[serde(default)]
struct Slot {
    slot: String,
    /// As it was called in the file that the mesh came from.
    imported: String,
    #[serde(rename = "default")]
    has: Option<String>,
}

#[derive(Deserialize)]
struct Listed {
    catalog_version: u64,
    materials: Vec<Entry>,
    /// By their paths. Older lists do not have them.
    #[serde(default)]
    ue_meshes: HashMap<String, Vec<Slot>>,
}

#[derive(Default, Deserialize)]
#[serde(default)]
struct Rules {
    version: u64,
    placeholder_folders: Vec<String>,
    materials: BTreeMap<String, BTreeMap<String, String>>,
}

/// Everything about one Unreal project.
#[derive(Debug, Default)]
pub struct Listing {
    pub materials: Vec<Material>,
    meshes: Vec<(String, Vec<Slot>)>,
    /// When it was taken from Unreal.
    pub taken: Option<SystemTime>,
    pub placeholders: Vec<String>,
    /// The settings cannot be read. They are not written then, either.
    pub trouble: Option<String>,
    /// As the files were when they were read.
    pub stamp: Stamp,
}

impl Listing {
    /// For the pictures of models.
    pub fn looks(&self) -> Looks {
        let mut l = Looks::default();
        let mut by_path = HashMap::new();
        for m in &self.materials {
            if let Some(c) = m.now().and_then(Choice::coat) {
                l.material(&m.name, c.clone());
                by_path.insert(m.path.as_str(), c);
            }
        }
        for (path, slots) in &self.meshes {
            let slots = slots.iter().map(|s| (s.slot.clone(), s.imported.clone(), s.has.as_deref().and_then(|p| by_path.get(p).cloned())));
            l.mesh(path.rsplit('/').next().unwrap_or(path), slots.collect());
        }
        l
    }

    /// Where Unreal has the materials of models.
    pub fn places(&self) -> Looks<String> {
        let mut l = Looks::default();
        for m in &self.materials {
            l.material(&m.name, m.path.clone());
        }
        for (path, slots) in &self.meshes {
            l.mesh(path.rsplit('/').next().unwrap_or(path), slots.iter().map(|s| (s.slot.clone(), s.imported.clone(), s.has.clone())).collect());
        }
        l
    }
}

pub type Stamp = [Option<SystemTime>; 2];

fn out_dir(uproject: &Path) -> PathBuf {
    loom_catalog::named(&uproject.with_file_name("Saved"), "Loom", OLD_DIR)
}

/// What Unreal wrote in the last `time`. A log of before says nothing about what went wrong now.
pub fn log_since(uproject: &Path, time: std::time::Duration) -> Option<PathBuf> {
    let p = out_dir(uproject).join("export_all.log");
    changed(&p).filter(|t| t.elapsed().map_or(true, |d| d <= time)).map(|_| p)
}

fn list_file(uproject: &Path) -> PathBuf {
    out_dir(uproject).join("all_materials.json")
}

/// Changes only when Unreal has been asked; the list itself is also made anew after every choice.
fn raw_file(uproject: &Path) -> PathBuf {
    out_dir(uproject).join("all_materials_raw.json")
}

fn settings_file(uproject: &Path) -> PathBuf {
    loom_catalog::named(uproject.parent().unwrap_or(Path::new("")), SETTINGS, OLD_SETTINGS)
}

fn changed(p: &Path) -> Option<SystemTime> {
    std::fs::metadata(p).and_then(|m| m.modified()).ok()
}

pub fn stamp(uproject: &Path) -> Stamp {
    [changed(&list_file(uproject)), changed(&settings_file(uproject))]
}

fn json<T: serde::de::DeserializeOwned>(p: &Path) -> Result<Option<T>> {
    match std::fs::read(p) {
        Ok(b) => Ok(Some(serde_json::from_slice(b.strip_prefix(b"\xef\xbb\xbf").unwrap_or(&b)).with_context(|| format!("{} を読めません", p.display()))?)),
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ok(None),
        Err(e) => Err(e).with_context(|| format!("{} を読めません", p.display())),
    }
}

/// Nothing if there is no list yet. Looks for every picture, so not on the thread of the window.
pub fn read(uproject: &Path) -> Result<Option<Listing>> {
    if !uproject.is_file() {
        bail!("UE プロジェクトが見つかりません: {}", uproject.display());
    }
    let stamp = stamp(uproject);
    let (rules, trouble) = match json::<Rules>(&settings_file(uproject)) {
        Ok(Some(r)) if r.version != VERSION => (Rules::default(), Some(format!("{SETTINGS} は対応していない版です"))),
        Ok(r) => (r.unwrap_or_default(), None),
        Err(e) => (Rules::default(), Some(format!("{e:#}"))),
    };
    let Some(all) = json::<Listed>(&list_file(uproject))? else { return Ok(None) };
    if all.catalog_version != 1 {
        bail!("対応していない形式の一覧です。UE から取得し直してください");
    }
    let dir = out_dir(uproject);
    // The same picture is in many materials.
    let mut known: HashMap<PathBuf, Option<u64>> = HashMap::new();
    let time = |p: &Path| std::fs::metadata(p).ok().filter(|m| m.is_file()).map(|m| m.modified().ok().and_then(|t| t.duration_since(SystemTime::UNIX_EPOCH).ok()).map_or(0, |d| d.as_millis() as u64));
    let mut find = |c: &mut Choice| {
        let all = c.source.iter().map(PathBuf::from).chain(c.png.iter().map(|p| dir.join(p.replace('/', "\\"))));
        let here = all.into_iter().find_map(|p| known.entry(p.clone()).or_insert_with(|| time(&p)).map(|t| (p, t)));
        (c.file, c.made) = here.map_or((None, 0), |(p, t)| (Some(p), t));
    };
    let mut materials: Vec<Material> = all.materials.into_iter().map(|mut e| {
        e.base_color_options.iter_mut().for_each(&mut find);
        // What the user chose is one of the choices. If it is not chosen any more, this says nothing.
        let own = e.base_color_by == "material" || e.base_color_options.iter().any(|c| c.initial);
        let mut other = Choice {
            texture: e.textures.remove("base_color"),
            color: e.base_color,
            source: e.source_info.remove("base_color").and_then(|s| s.first),
            png: e.texture_files.remove("base_color"),
            ..Default::default()
        };
        find(&mut other);
        let other = Some(other).filter(|o| !own && (o.texture.is_some() || o.color.is_some()));
        let mut m = Material { path: e.path, name: e.name, parent: e.parent, choices: e.base_color_options, other, picked: None, stale: false };
        m.choose(rules.materials.get(&m.path).and_then(|r| r.first_key_value()).map(|(k, n)| (k.clone(), n.clone())).as_ref());
        m
    }).collect();
    materials.sort_by_cached_key(|m| (m.name.to_lowercase(), m.path.clone()));
    let taken = changed(&raw_file(uproject)).or(stamp[0]);
    let placeholders = rules.placeholder_folders.iter().map(|f| f.trim_end_matches('/').to_string()).collect();
    Ok(Some(Listing { materials, meshes: all.ue_meshes.into_iter().collect(), taken, placeholders, trouble, stamp }))
}

/// Folders with textures that materials have, whether or not they are used.
pub fn texture_folders(uproject: &Path) -> Result<Vec<String>> {
    #[derive(Deserialize)]
    struct Raw {
        textures: HashMap<String, IgnoredAny>,
    }
    let raw = json::<Raw>(&raw_file(uproject))?.context("先に UE から取得してください")?;
    let all: BTreeSet<String> = raw.textures.into_keys().filter(|t| t.starts_with("/Game/")).filter_map(|t| t.rsplit_once('/').map(|p| p.0.to_string())).collect();
    Ok(all.into_iter().collect())
}

fn change(uproject: &Path, f: impl FnOnce(&mut serde_json::Map<String, serde_json::Value>)) -> Result<()> {
    loom_catalog::change_named(uproject.parent().context("no parent")?, SETTINGS, OLD_SETTINGS, |all| {
        if all.get("version").is_some_and(|v| v.as_u64() != Some(VERSION)) {
            bail!("{SETTINGS} は対応していない版なので、書き換えませんでした");
        }
        all.entry("version").or_insert(VERSION.into());
        f(all);
        Ok(())
    })
}

/// Writes what one material uses, or that it is up to the scripts again. All else in the file stays.
pub fn save_choice(uproject: &Path, material: &str, choice: Option<(&str, &str)>) -> Result<()> {
    change(uproject, |all| {
        let list = all.entry("materials").or_insert_with(|| serde_json::json!({}));
        let Some(list) = list.as_object_mut() else { return };
        match choice {
            Some((kind, name)) => drop(list.insert(material.into(), serde_json::json!({ kind: name }))),
            None => drop(list.remove(material)),
        }
        if list.is_empty() {
            all.remove("materials");
        }
    })
}

pub fn save_placeholders(uproject: &Path, folders: &[String]) -> Result<()> {
    change(uproject, |all| drop(all.insert("placeholder_folders".into(), folders.into())))
}

/// Commas and spaces of an input method count, too: any of these, each of which may be several words.
pub fn names(text: &str) -> Vec<Vec<String>> {
    let any = text.split([',', '、', '，']).map(|p| p.split_whitespace().map(str::to_lowercase).collect::<Vec<_>>());
    any.filter(|w| !w.is_empty()).collect()
}

pub fn matches(name: &str, any: &[Vec<String>]) -> bool {
    let name = name.to_lowercase();
    any.is_empty() || any.iter().any(|all| all.iter().all(|w| name.contains(w)))
}

/// `folder` itself, or below it.
pub fn within(path: &str, folder: &str) -> bool {
    path.strip_prefix(folder).is_some_and(|r| r.starts_with('/'))
}

// ---- running the scripts ----

#[derive(Clone, Copy, PartialEq, Debug)]
pub enum Job {
    /// Starts Unreal without a window.
    Take,
    /// Only makes the list again from what was taken before.
    Apply,
}

const SCRIPTS: [(&str, &[u8]); 4] = [
    ("ue_export_all.ps1", include_bytes!("../../../tools/ue_to_maya/ue_export_all.ps1")),
    ("ue_export_materials.py", include_bytes!("../../../tools/ue_to_maya/ue_export_materials.py")),
    ("resolve_materials.py", include_bytes!("../../../tools/ue_to_maya/resolve_materials.py")),
    ("material_graph.py", include_bytes!("../../../tools/ue_to_maya/material_graph.py")),
];

/// Unreal takes the path of a script apart at spaces, which the name of a user may have.
fn without_spaces(p: &Path) -> Result<PathBuf> {
    use windows::Win32::Storage::FileSystem::GetShortPathNameW;
    use windows::core::HSTRING;
    if !p.to_string_lossy().contains(' ') {
        return Ok(p.into());
    }
    let mut short = [0u16; 1024];
    let n = unsafe { GetShortPathNameW(&HSTRING::from(p.as_os_str()), Some(&mut short)) } as usize;
    let short = String::from_utf16_lossy(&short[..n.min(short.len())]);
    if n == 0 || short.contains(' ') {
        bail!("スクリプトを置くフォルダのパスに空白があるため、UE から取得できません: {}", p.display());
    }
    Ok(short.into())
}

/// The scripts come with the app and are laid down for the programs that run them.
fn lay_down() -> Result<PathBuf> {
    let dir = loom_catalog::data_roots()?.1.join("ue_to_maya");
    std::fs::create_dir_all(&dir)?;
    for (name, bytes) in SCRIPTS {
        let p = dir.join(name);
        if std::fs::read(&p).ok().as_deref() != Some(bytes) {
            std::fs::write(&p, bytes).with_context(|| format!("{} に書き込めません", p.display()))?;
        }
    }
    without_spaces(&dir)
}

/// A process with all that it starts. They end when this is dropped, also when the app itself ends.
struct Family(windows::Win32::Foundation::HANDLE);

impl Family {
    fn of(child: &std::process::Child) -> Result<Self> {
        use std::os::windows::io::AsRawHandle;
        use windows::Win32::Foundation::HANDLE;
        use windows::Win32::System::JobObjects::*;
        unsafe {
            let f = Self(CreateJobObjectW(None, windows::core::PCWSTR::null())?);
            let mut limits = JOBOBJECT_EXTENDED_LIMIT_INFORMATION::default();
            limits.BasicLimitInformation.LimitFlags = JOB_OBJECT_LIMIT_KILL_ON_JOB_CLOSE;
            SetInformationJobObject(f.0, JobObjectExtendedLimitInformation, &limits as *const _ as *const _, size_of_val(&limits) as u32)?;
            AssignProcessToJobObject(f.0, HANDLE(child.as_raw_handle()))?;
            Ok(f)
        }
    }
}

impl Drop for Family {
    fn drop(&mut self) {
        let _ = unsafe { windows::Win32::Foundation::CloseHandle(self.0) };
    }
}

/// Paths come by way of variables: no part of them is read as a command. The console would not write Japanese.
const RUN: &str = "[Console]::OutputEncoding = [Text.Encoding]::UTF8; $a = @{ UProject = $env:LOOM_UPROJECT }; if ($env:LOOM_APPLY) { $a.ApplyOnly = $true }; \
    try { & $env:LOOM_SCRIPT @a | Out-Null } catch { [Console]::Out.WriteLine('LOOM-ERROR ' + ($_.Exception.Message -replace '\\s*[\\r\\n]+\\s*', ' ')); exit 1 }";

/// Runs to the end, or until `stop` is set. None: it was stopped.
pub fn run(job: Job, uproject: &Path, stop: &Arc<AtomicBool>) -> Result<Option<()>> {
    use std::os::windows::process::CommandExt;
    let dir = lay_down()?;
    let mut cmd = Command::new("powershell.exe");
    cmd.args(["-NoProfile", "-NonInteractive", "-ExecutionPolicy", "Bypass", "-Command", RUN])
        .env("LOOM_SCRIPT", dir.join(SCRIPTS[0].0)).env("LOOM_UPROJECT", uproject)
        .stdin(Stdio::null()).stdout(Stdio::piped()).stderr(Stdio::null())
        .creation_flags(0x0800_0000 /* no window */);
    if job == Job::Apply { cmd.env("LOOM_APPLY", "1") } else { cmd.env_remove("LOOM_APPLY") };
    let mut child = cmd.spawn().context("PowerShell を起動できません")?;
    let family = match Family::of(&child) {
        Ok(f) => f,
        Err(e) => {
            // Without it, stopping would leave Unreal running unseen.
            let _ = child.kill();
            return Err(e.context("取得の処理を準備できません"));
        }
    };
    let mut out = child.stdout.take().context("no output")?;
    let text = std::thread::spawn(move || {
        let mut b = vec![];
        let _ = out.read_to_end(&mut b);
        String::from_utf8_lossy(&b).into_owned()
    });
    let status = loop {
        if stop.load(Ordering::Relaxed) {
            drop(family);
            let _ = child.wait();
            return Ok(None);
        }
        if let Some(s) = child.try_wait()? {
            break s;
        }
        std::thread::sleep(std::time::Duration::from_millis(100));
    };
    // Whatever is left of it would keep its output open.
    drop(family);
    let text = text.join().unwrap_or_default();
    crate::log(|| format!("{job:?}: {status} {}", text.trim()));
    if status.success() {
        return Ok(Some(()));
    }
    let why = text.lines().rev().find_map(|l| l.trim_start_matches('\u{feff}').strip_prefix("LOOM-ERROR "));
    bail!("{}", why.unwrap_or("処理が途中で終わりました"))
}

#[cfg(test)]
mod tests {
    use super::*;
    use core::prelude::v1::test;
    use std::fs;

    /// A project with a list as the scripts write it.
    fn project(d: &Path, rules: Option<&str>) -> PathBuf {
        let up = d.join("P.uproject");
        fs::create_dir_all(out_dir(&up).join("textures")).unwrap();
        fs::write(&up, "{}").unwrap();
        fs::write(d.join("a.png"), "x").unwrap();
        fs::write(out_dir(&up).join("textures/b.png"), "x").unwrap();
        let a = d.join("a.png").to_string_lossy().replace('\\', "/");
        let list = serde_json::json!({"catalog_version": 1, "meshes": {}, "materials": [
            {"path": "/Game/M/Sub/MI_b", "name": "MI_b", "parent": "/Game/M/MM", "base_color_by": "auto", "textures": {"base_color": "/Game/T/A.A"}, "source_info": {"base_color": {"first": a}}, "scalars": {"x": 1},
             "base_color_options": [
                {"parameter": "Base", "texture": "/Game/T/A.A", "mask": false, "initial": true, "selected": true, "source": a},
                {"parameter": null, "texture": "/Game/T/B.B", "mask": false, "initial": false, "selected": false, "png": "textures/b.png"},
                {"parameter": "M", "texture": "/Game/T/C.C", "mask": true, "initial": false, "selected": false, "source": "Q:/gone.png"},
                {"parameter": "Tint", "color": [1.0, 0.5, 0.0, 1.0], "mask": false, "initial": false, "selected": false}]},
            {"path": "/Game/M/MI_a", "name": "MI_a", "parent": "/Game/M/MM", "base_color_by": "parent", "textures": {}, "use_texture": false, "base_color": [0.0, 0.0, 2.0, 1.0], "base_color_options": []},
            {"path": "/Game/M2/MI_c", "name": "MI_c", "parent": "/Game/M/MM", "base_color_by": "auto", "textures": {"base_color": "/Game/T/Sky.Sky"}, "base_color_options": []},
            {"path": "/Game/M2/MI_d", "name": "MI_d", "parent": "/Game/M/MM", "base_color_by": "auto", "textures": {}, "base_color_options": []}]});
        fs::write(list_file(&up), list.to_string()).unwrap();
        fs::write(raw_file(&up), r#"{"textures":{"/Game/T/A.A":{},"/Game/T/X/B.B":{"png":null},"/Engine/E.E":{}},"graphs":{}}"#).unwrap();
        if let Some(r) = rules {
            fs::write(settings_file(&up), r).unwrap();
        }
        up
    }

    #[test]
    fn what_is_read() {
        let d = tempfile::tempdir().unwrap();
        let up = project(d.path(), None);
        let l = read(&up).unwrap().unwrap();
        assert_eq!(l.materials.iter().map(|m| (m.name.as_str(), m.state(), m.mixed())).collect::<Vec<_>>(), [("MI_a", State::Solid, None), ("MI_b", State::Texture, Some(2)), ("MI_c", State::Lost, None), ("MI_d", State::None, None)]);
        assert_eq!((l.materials[0].now().unwrap().name(), l.materials[2].now().unwrap().name()), ("#0000ff".into(), "Sky".into()));
        let b = &l.materials[1];
        assert_eq!(b.choices.iter().map(|c| (c.name(), c.file.is_some())).collect::<Vec<_>>(), [("a.png".into(), true), ("B".into(), true), ("gone.png".into(), false), ("#ffbc00".into(), false)]);
        assert!(l.taken.is_some() && l.trouble.is_none() && b.other.is_none() && !b.stale);
        assert_eq!(texture_folders(&up).unwrap(), ["/Game/T", "/Game/T/X"]);
        // Nothing yet, and not what it should be.
        fs::write(list_file(&up), "{").unwrap();
        assert!(read(&up).is_err());
        fs::remove_file(list_file(&up)).unwrap();
        assert!(read(&up).unwrap().is_none() && read(&d.path().join("no.uproject")).is_err());
    }

    #[test]
    fn looks_for_models() {
        let d = tempfile::tempdir().unwrap();
        let up = project(d.path(), None);
        let list = list_file(&up);
        let mut v: serde_json::Value = serde_json::from_slice(&fs::read(&list).unwrap()).unwrap();
        let l = read(&up).unwrap().unwrap();
        let (solid, name) = l.materials.iter().find(|m| m.state() == State::Solid).map(|m| (m.path.clone(), m.name.clone())).unwrap();
        v["ue_meshes"] = serde_json::json!({"/Game/E/SM_A": [{"slot": "Wall", "imported": "lambert2", "default": solid}, {"slot": "x", "imported": "x", "default": null}]});
        fs::write(&list, v.to_string()).unwrap();
        let all = read(&up).unwrap().unwrap();
        let (l, p) = (all.looks(), all.places());
        assert_eq!((p.of("", &name, false), p.of("SM_A", "lambert2", false), p.of("SM_A", "x", false)), (Some(&solid), Some(&solid), None));
        assert!(matches!(l.of("nothing", &name, false), Some(Coat::Color(_))));
        // The stand-in of Unreal is no look.
        let c = |t: &str| Choice { texture: Some(t.into()), file: Some("D:/a.png".into()), ..Default::default() }.coat().is_some();
        assert!(c("/Game/T/A.A") && !c("/Engine/EngineMaterials/DefaultDiffuse.DefaultDiffuse"));
        assert_eq!((l.of("sm_a", "lambert2", false), l.of("SM_A", "x", false), l.of("SM_B", "lambert2", false)), (l.of("", &name, false), None, None));
    }

    #[test]
    fn choices_are_kept_beside_the_rules_of_others() {
        let d = tempfile::tempdir().unwrap();
        let rules = r#"{"version":1,"placeholder_folders":["/Game/P/"],"parents":{"/Game/M/MM":{"texture":["Z","A"]}},"mine":7}"#;
        let up = project(d.path(), Some(rules));
        let b = |up: &Path| read(up).unwrap().unwrap().materials.remove(1);
        let before = b(&up);
        save_choice(&up, &before.path, Some(before.choices[3].key())).unwrap();
        assert_eq!((b(&up).picked, b(&up).state()), (Some(3), State::Solid));
        // One without a parameter goes by its path.
        save_choice(&up, &before.path, Some(before.choices[1].key())).unwrap();
        assert_eq!(b(&up).picked, Some(1));
        let text = || fs::read_to_string(settings_file(&up)).unwrap();
        assert!(text().contains("/Game/T/B.B") && text().contains("\"Z\"") && text().contains("mine"));
        save_choice(&up, &before.path, Some(("texture", "Gone"))).unwrap();
        assert!(b(&up).stale && b(&up).now() == before.now());
        save_choice(&up, &before.path, None).unwrap();
        assert!(!text().contains("materials") && !b(&up).stale);
        assert_eq!(read(&up).unwrap().unwrap().placeholders, ["/Game/P"]);
        save_placeholders(&up, &["/Game/Q".into()]).unwrap();
        assert!(text().contains("/Game/Q") && text().contains("parents") && !text().contains("/Game/P/"));
        // What cannot be read is not written over.
        for bad in ["{ broken", r#"{"version":2}"#] {
            fs::write(settings_file(&up), bad).unwrap();
            assert!(save_choice(&up, "x", Some(("color", "c"))).is_err() && read(&up).unwrap().unwrap().trouble.is_some());
            assert_eq!(text(), bad);
        }
    }

    /// Read as they are, and renamed when something is written: the settings here, the folder by the script.
    #[test]
    fn files_with_the_old_names() {
        let d = tempfile::tempdir().unwrap();
        loom_catalog::use_data_dir(&d.path().join("data"));
        let up = d.path().join("P.uproject");
        fs::write(&up, r#"{"EngineAssociation":"0.0-none"}"#).unwrap();
        let old = d.path().join("Saved").join(OLD_DIR);
        fs::create_dir_all(&old).unwrap();
        fs::write(old.join("all_materials.json"), r#"{"catalog_version":1,"materials":[]}"#).unwrap();
        fs::write(d.path().join(OLD_SETTINGS), r#"{"version":1,"placeholder_folders":["/Game/P/"]}"#).unwrap();
        assert_eq!(read(&up).unwrap().unwrap().placeholders, ["/Game/P"]);
        save_choice(&up, "/Game/M", Some(("color", "c"))).unwrap();
        assert!(!d.path().join(OLD_SETTINGS).exists() && fs::read_to_string(d.path().join(SETTINGS)).unwrap().contains("/Game/P/"));
        // It goes no further without what Unreal wrote.
        run(Job::Apply, &up, &Arc::new(AtomicBool::new(false))).unwrap_err();
        assert!(!old.exists() && read(&up).unwrap().is_some());
        assert!(d.path().join("Saved/Loom/all_materials.json").is_file());
    }

    #[test]
    fn names_and_folders() {
        let m = |t: &str| ["MI_Bld_Wall", "MI_Prop_Wood", "MI_Prop_Iron"].iter().filter(|n| matches(n, &names(t))).count();
        assert_eq!([m(""), m("bld, prop wood"), m("prop　wood"), m("ＢＬＤ"), m("prop、bld"), m(" , "), m("x")], [3, 2, 1, 0, 3, 3, 0]);
        assert!(within("/Game/A/M", "/Game/A") && within("/Game/A/B/M", "/Game/A") && !within("/Game/AB/M", "/Game/A"));
        assert_eq!([screen([0.0, 1.0, 9.0, 1.0]), screen([f32::NAN, 0.214_041, -1.0, 0.0])], [0x00ffff, 0x007f00]);
    }

    /// Without Unreal: what goes wrong is told in words.
    #[test]
    fn trouble_is_told() {
        let d = tempfile::tempdir().unwrap();
        loom_catalog::use_data_dir(&d.path().join("data"));
        let up = d.path().join("名前 と空白.uproject");
        fs::write(&up, r#"{"EngineAssociation":"0.0-none"}"#).unwrap();
        let stop = Arc::new(AtomicBool::new(false));
        let e = run(Job::Apply, &up, &stop).unwrap_err().to_string();
        assert!(e.contains("書き出してください"), "{e}");
        let e = run(Job::Take, &up, &stop).unwrap_err().to_string();
        assert!(e.contains("見つかりません") && e.contains("0.0-none"), "{e}");
        stop.store(true, Ordering::Relaxed);
        assert!(run(Job::Take, &up, &stop).unwrap().is_none());
        // Only a log of this time is shown.
        let hour = std::time::Duration::from_secs(3600);
        assert_eq!(log_since(&up, hour), None);
        let log = out_dir(&up).join("export_all.log");
        fs::write(&log, "x").unwrap();
        assert_eq!(log_since(&up, hour), Some(log.clone()));
        fs::File::options().write(true).open(&log).unwrap().set_modified(SystemTime::now() - 2 * hour).unwrap();
        assert_eq!(log_since(&up, hour), None);
    }
}
