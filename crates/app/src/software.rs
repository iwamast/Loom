//! The programs that are installed here, for their icons. None of these comes with the app: they belong to their makers.
use std::collections::HashSet;
use std::path::{Path, PathBuf};

/// Those that make assets, and what is used beside them, in this order. Others are not offered: a start menu is full of
/// games and tools of Windows.
const FIRST: [&str; 71] = [
    "unreal", "houdini", "maya", "3ds max", "blender", "substance", "photoshop", "illustrator", "after effects", "pureref", "zbrush", "marmoset", "marvelous", "speedtree", "rizomuv", "gaea",
    "world machine", "world creator", "embergen", "liquigen", "nuke", "davinci resolve", "premiere", "clip studio", "krita", "gimp", "affinity", "cinema 4d", "motionbuilder", "mudbox", "cascadeur", "modo",
    "rhino", "plasticity", "3dcoat", "3d-coat", "quixel", "terragen", "plantfactory", "plantcatalog", "tree it", "texturepacker", "connecter", "polydex", "qgis", "grass gis", "saga gis", "realitycapture", "realityscan", "metashape", "instamat", "material maker", "vroid", "live2d", "spine", "aseprite", "lightroom", "indesign",
    "media encoder", "audition", "adobe bridge", "unity", "godot", "visual studio", "rider", "renderdoc", "perforce", "p4v", "github desktop", "figma", "obsidian",
];
/// Shortcuts beside a program that only lead to its papers, or away with it.
const NOT: [&str; 17] = ["report a problem", "installer", "command prompt", "uninstall", "アンインストール", "readme", "read me", "release notes", "license", "manual", "マニュアル", "documentation", "ドキュメント", "website", "web site", "help", "ヘルプ"];

fn walk(dir: &Path, deep: usize, out: &mut Vec<PathBuf>) {
    for e in std::fs::read_dir(dir).into_iter().flatten().flatten() {
        let (p, Ok(kind)) = (e.path(), e.file_type()) else { continue };
        if kind.is_dir() {
            if deep > 0 {
                walk(&p, deep - 1, out);
            }
        } else if p.extension().is_some_and(|x| x.eq_ignore_ascii_case("lnk") || x.eq_ignore_ascii_case("url")) {
            out.push(p);
        }
    }
}

/// The launcher makes no shortcuts for its engines, but keeps a list of them.
fn engines(list: &str) -> Vec<(String, PathBuf)> {
    let v: serde_json::Value = serde_json::from_str(list.trim_start_matches('\u{feff}')).unwrap_or_default();
    v["InstallationList"].as_array().into_iter().flatten().filter_map(|i| {
        let version = i["AppName"].as_str()?.strip_prefix("UE_")?;
        let bin = Path::new(i["InstallLocation"].as_str()?).join("Engine").join("Binaries").join("Win64");
        // The older one has another name.
        let exe = ["UnrealEditor.exe", "UE4Editor.exe"].map(|n| bin.join(n)).into_iter().find(|p| p.exists())?;
        Some((format!("Unreal Engine {version}"), exe))
    }).collect()
}

/// Names and where their icons are: a shortcut, or the program.
fn sorted(v: Vec<(String, PathBuf)>) -> Vec<(String, PathBuf)> {
    let mut seen = HashSet::new();
    let mut v: Vec<_> = v.into_iter().filter_map(|(name, p)| {
        let low = name.to_lowercase();
        let at = FIRST.iter().position(|f| low.contains(f))?;
        (!NOT.iter().any(|n| low.contains(n)) && seen.insert(low.clone())).then_some((at, low, name, p))
    }).collect();
    v.sort();
    v.into_iter().map(|(_, _, name, p)| (name, p)).collect()
}

/// Reads the start menu. Not for the thread that draws.
pub fn installed() -> Vec<(String, PathBuf)> {
    let dir = |v: &str| std::env::var_os(v).map(PathBuf::from);
    let mut links = vec![];
    for d in ["APPDATA", "ProgramData"].into_iter().filter_map(dir) {
        walk(&d.join(r"Microsoft\Windows\Start Menu\Programs"), 4, &mut links);
    }
    let list = dir("ProgramData").and_then(|d| std::fs::read_to_string(d.join(r"Epic\UnrealEngineLauncher\LauncherInstalled.dat")).ok());
    let mut v = list.map(|l| engines(&l)).unwrap_or_default();
    // Only of those that are offered it is asked where they lead. One that leads nowhere must not hide another of its name.
    let links = links.into_iter().filter(|p| !p.file_stem().is_some_and(|n| sorted(vec![(n.to_string_lossy().into_owned(), p.clone())]).is_empty()));
    let links = crate::shellicon::leading(links.collect());
    v.extend(links.into_iter().filter_map(|p| Some((p.file_stem()?.to_string_lossy().into_owned(), p))));
    // Some are named after the program with its ending.
    v.iter_mut().for_each(|x| if let Some(n) = x.0.strip_suffix(".exe") { x.0 = n.into() });
    sorted(v)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn programs_in_order() {
        let v = ["Zoom", "Blender 4.2", "Uninstall Blender", "Adobe Photoshop 2025", "zoom", "Autodesk Maya 2025", "Maya Help"].map(|n| (n.to_string(), PathBuf::from(n)));
        assert_eq!(sorted(v.into()).into_iter().map(|x| x.0).collect::<Vec<_>>(), ["Autodesk Maya 2025", "Blender 4.2", "Adobe Photoshop 2025"]);
        let d = tempfile::tempdir().unwrap();
        let bin = d.path().join("Engine").join("Binaries").join("Win64");
        std::fs::create_dir_all(&bin).unwrap();
        std::fs::write(bin.join("UnrealEditor.exe"), "").unwrap();
        let list = serde_json::json!({ "InstallationList": [{ "AppName": "UE_5.4", "InstallLocation": d.path() }, { "AppName": "UE_5.1", "InstallLocation": "C:/gone" }, { "AppName": "Other" }] }).to_string();
        assert_eq!(engines(&list), [("Unreal Engine 5.4".to_string(), bin.join("UnrealEditor.exe"))]);
        assert!(engines("broken").is_empty());
    }
}
