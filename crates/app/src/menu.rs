//! What the context menu holds, and starting other programs from it. Only data, nothing about drawing.
use clio_catalog::{Kind, load_config, save_config};
use serde::{Deserialize, Serialize};
use std::ffi::OsString;
use std::path::{Path, PathBuf};

const FILE: &str = "menu.json";
pub const LINE: &str = "-";

/// Version of the file that brought them, what they come after, and the new commands.
const NEW: [(u32, &str, &[&str]); 3] = [(2, "favorite", &["shelf", "collect", "color"]), (3, "copy-path", &["copy-var"]), (4, "open", &["open-with"])];

/// Id, name, and the key unless it can be changed (`keys::GROUPS`).
pub const COMMANDS: &[(&str, &str, &str)] = &[
    ("open", "開く", "Enter"),
    ("open-with", "プログラムから開く", ""),
    ("open-tab", "新しいタブで開く", ""),
    ("quick", "クイックルック", ""),
    ("cut", "切り取り", "Ctrl+X"),
    ("copy", "コピー", "Ctrl+C"),
    ("paste", "貼り付け", "Ctrl+V"),
    ("copy-path", "パスをコピー", ""),
    ("copy-var", "変数つきパスをコピー", ""),
    ("rename", "名前の変更", ""),
    ("delete", "削除（ごみ箱へ）", "Delete"),
    ("new-folder", "新しいフォルダー", ""),
    ("zip", "zip に圧縮", ""),
    ("unpack", "フォルダを作って解凍", ""),
    ("unpack-here", "ここに解凍", ""),
    ("favorite", "お気に入りに追加／外す", ""),
    ("shelf", "シェルフに追加", ""),
    ("collect", "コレクションに追加…", ""),
    ("color", "フォルダの色…", ""),
    ("reveal", "エクスプローラーで表示", ""),
    ("undo", "元に戻す", "Ctrl+Z"),
    ("redo", "やり直し", "Ctrl+Y"),
    ("select-all", "すべて選択", "Ctrl+A"),
    ("windows", "Windows の右クリックメニューを表示", ""),
];

#[derive(Clone, Copy, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum For {
    #[default]
    Both,
    Files,
    Folders,
}

/// How the program gets the selected paths besides its arguments.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Tool {
    pub id: String,
    pub name: String,
    pub exe: String,
    /// Split into arguments at spaces outside of quotes; `{…}` is filled in after that.
    pub args: String,
    /// Where it starts; empty for the open folder.
    pub folder: String,
    /// Without dots, separated by commas or spaces; empty for all.
    pub exts: String,
    pub on: For,
    pub min: usize,
    /// 0 for no limit.
    pub max: usize,
    /// Write the paths to its standard input, in UTF-16 with `?` after each: what PowerRename reads.
    pub pipe: bool,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Menu {
    pub version: u32,
    /// For files and folders: ids of commands, `tool:` ids, and lines.
    pub items: Vec<String>,
    /// For the empty area of a folder.
    pub blank: Vec<String>,
    pub tools: Vec<Tool>,
}

const POWER_RENAME: &str = r"PowerToys\WinUI3Apps\PowerToys.PowerRename.exe";

/// Both were tried with several files, folders, spaces and Japanese names (docs/STEP4_REPORT.md).
fn known_tools() -> Vec<Tool> {
    let power = [("LOCALAPPDATA", POWER_RENAME), ("ProgramFiles", POWER_RENAME)].iter().filter_map(|(v, p)| Some(PathBuf::from(std::env::var_os(v)?).join(p))).collect::<Vec<_>>();
    let power = power.iter().find(|p| p.exists()).or(power.first());
    vec![
        Tool {
            id: "bru".into(), name: "Bulk Rename Utility で名前を変更".into(), exe: r"%ProgramFiles%\Bulk Rename Utility\Bulk Rename Utility.exe".into(),
            args: "/items:{files:|}".into(), min: 1, ..Default::default()
        },
        Tool { id: "powerrename".into(), name: "PowerRename で名前を変更".into(), exe: power.map_or(String::new(), |p| p.to_string_lossy().into_owned()), min: 1, pipe: true, ..Default::default() },
    ]
}

impl Default for Menu {
    fn default() -> Self {
        let v = |s: &str| s.split(' ').map(str::to_string).collect();
        Self {
            version: 4,
            items: v("open open-with open-tab quick - cut copy paste copy-path copy-var - rename tool:bru tool:powerrename delete - zip unpack unpack-here - favorite shelf collect color - reveal windows"),
            blank: v("new-folder paste - undo redo - select-all copy-path copy-var - reveal windows"),
            tools: known_tools(),
        }
    }
}

/// Of a command whose key is always the same.
pub fn fixed_key(id: &str) -> &'static str {
    COMMANDS.iter().find(|c| c.0 == id).map_or("", |c| c.2)
}

impl Menu {
    /// A message when the file could not be used; it is left as it is until something is changed.
    pub fn load() -> (Self, Option<String>) {
        match load_config(FILE) {
            Ok(Some(m)) => (Self::renewed(m), None),
            Ok(None) => (Self::default(), None),
            Err(e) => (Self::default(), Some(format!("メニューの設定を読めないため、初期状態で表示します: {e:#}"))),
        }
    }

    /// A menu from before gets the commands that are new, and is otherwise left as the user made it.
    fn renewed(mut m: Self) -> Self {
        for (_, after, new) in NEW.iter().filter(|n| n.0 > m.version) {
            for (list, all) in [(&mut m.items, true), (&mut m.blank, false)] {
                let at = list.iter().position(|i| i == after);
                // The menu of the empty area gets them only beside what they belong to.
                let Some(at) = at.map(|i| i + 1).or(all.then_some(list.len())) else { continue };
                let new: Vec<String> = new.iter().filter(|n| !list.iter().any(|i| i == *n)).map(|n| n.to_string()).collect();
                list.splice(at..at, new);
            }
        }
        m.version = m.version.max(Self::default().version);
        m
    }

    pub fn save(&self) -> anyhow::Result<()> {
        save_config(FILE, self)
    }

    pub fn list(&mut self, blank: bool) -> &mut Vec<String> {
        if blank { &mut self.blank } else { &mut self.items }
    }

    pub fn tool(&self, entry: &str) -> Option<&Tool> {
        let id = entry.strip_prefix("tool:")?;
        self.tools.iter().find(|t| t.id == id)
    }

    pub fn label(&self, entry: &str) -> String {
        if let Some(c) = COMMANDS.iter().find(|c| c.0 == entry) {
            return c.1.into();
        }
        self.tool(entry).map_or_else(|| format!("（不明: {entry}）"), |t| t.name.clone())
    }

    /// What can still be added to a list.
    pub fn missing(&self, blank: bool) -> Vec<String> {
        let have = if blank { &self.blank } else { &self.items };
        let all = COMMANDS.iter().map(|c| c.0.to_string()).chain(self.tools.iter().map(|t| format!("tool:{}", t.id)));
        all.filter(|c| !have.contains(c)).collect()
    }

    /// Replaces the tool of the same id, or adds it to the menu of items.
    pub fn put_tool(&mut self, mut t: Tool) {
        if t.id.is_empty() {
            t.id = (1..).map(|n| format!("t{n}")).find(|i| !self.tools.iter().any(|t| t.id == *i)).unwrap();
            let at = self.items.iter().rposition(|i| i.starts_with("tool:")).map_or(self.items.len(), |i| i + 1);
            self.items.insert(at, format!("tool:{}", t.id));
        }
        match self.tools.iter_mut().find(|o| o.id == t.id) {
            Some(o) => *o = t,
            None => self.tools.push(t),
        }
    }

    /// The first order again. Tools that were added stay in the menu of items.
    pub fn reset(&mut self, blank: bool) {
        let own: Vec<String> = self.tools.iter().map(|t| format!("tool:{}", t.id)).filter(|t| !Self::default().items.contains(t)).collect();
        for t in known_tools() {
            if !self.tools.iter().any(|o| o.id == t.id) {
                self.tools.push(t);
            }
        }
        let mut d = Self::default();
        if !blank {
            let at = d.items.iter().rposition(|i| i.starts_with("tool:")).map_or(0, |i| i + 1);
            d.items.splice(at..at, own);
        }
        *self.list(blank) = std::mem::take(d.list(blank));
    }

    pub fn remove_tool(&mut self, id: &str) {
        self.tools.retain(|t| t.id != id);
        let entry = format!("tool:{id}");
        self.items.retain(|i| *i != entry);
        self.blank.retain(|i| *i != entry);
    }
}

/// Leaves out what `fits` refuses, and lines with nothing on one side.
pub fn shown(list: &[String], fits: impl Fn(&str) -> bool) -> Vec<String> {
    let mut v: Vec<String> = vec![];
    for i in list {
        if if i == LINE { v.last().is_some_and(|l| l != LINE) } else { fits(i) } {
            v.push(i.clone());
        }
    }
    if v.last().is_some_and(|l| l == LINE) {
        v.pop();
    }
    v
}

/// `%NAME%` from the environment.
fn expand(s: &str) -> String {
    let mut out = String::new();
    let mut parts = s.split('%');
    out += parts.next().unwrap_or_default();
    let mut rest: Vec<&str> = parts.collect();
    while let [name, after, ..] = rest[..] {
        match std::env::var(name) {
            Ok(v) if !name.is_empty() => {
                out += &v;
                out += after;
                rest.drain(..2);
            }
            _ => {
                out.push('%');
                out += name;
                rest.drain(..1);
            }
        }
    }
    for r in rest {
        out.push('%');
        out += r;
    }
    out
}

fn split(args: &str) -> Vec<String> {
    let (mut v, mut now, mut quoted, mut any) = (vec![], String::new(), false, false);
    for c in args.chars() {
        match c {
            '"' => (quoted, any) = (!quoted, true),
            c if c.is_whitespace() && !quoted => {
                if any || !now.is_empty() {
                    v.push(std::mem::take(&mut now));
                }
                any = false;
            }
            c => now.push(c),
        }
    }
    if any || !now.is_empty() {
        v.push(now);
    }
    v
}

impl Tool {
    pub fn fits(&self, items: &[(Kind, &str)]) -> bool {
        let exts: Vec<String> = self.exts.split([',', ' ', '、', ';']).map(|e| e.trim().trim_start_matches(['*', '.']).to_lowercase()).filter(|e| !e.is_empty()).collect();
        items.len() >= self.min
            && (self.max == 0 || items.len() <= self.max)
            && items.iter().all(|(k, ext)| match k {
                Kind::Dir => self.on != For::Files && exts.is_empty(),
                _ => self.on != For::Folders && (exts.is_empty() || exts.contains(&ext.to_lowercase())),
            })
    }

    pub fn path(&self) -> PathBuf {
        PathBuf::from(expand(self.exe.trim().trim_matches('"')))
    }

    /// The arguments, one by one. `list` makes the list file when it is asked for.
    fn arguments(&self, files: &[PathBuf], folder: &Path, list: &mut dyn FnMut(bool) -> std::io::Result<PathBuf>) -> Result<Vec<OsString>, String> {
        let mut out = vec![];
        let join = |with: &str| files.iter().map(|f| f.to_string_lossy()).collect::<Vec<_>>().join(with);
        for a in split(&self.args) {
            if a == "{files}" {
                out.extend(files.iter().map(|f| f.clone().into_os_string()));
                continue;
            }
            // Filled in from left to right: a file name that contains `{folder}` stays as it is.
            let (mut s, mut rest) = (String::new(), a.as_str());
            while let Some((before, after)) = rest.split_once('{') {
                s += before;
                let Some((what, tail)) = after.split_once('}') else {
                    s.push('{');
                    rest = after;
                    continue;
                };
                let e = |e: std::io::Error| format!("一覧ファイルを作れません: {e}");
                match what {
                    "files" => s += &join(" "),
                    "file" => s += &files.first().map_or("".into(), |f| f.to_string_lossy()),
                    "folder" => s += &folder.to_string_lossy(),
                    "list" => s += &list(false).map_err(e)?.to_string_lossy(),
                    "list16" => s += &list(true).map_err(e)?.to_string_lossy(),
                    _ => match what.strip_prefix("files:") {
                        Some(with) => s += &join(with),
                        None => return Err(format!("引数の「{{{what}}}」は分かりません")),
                    },
                }
                rest = tail;
            }
            out.push((s + rest).into());
        }
        Ok(out)
    }

    /// Starts it directly, not through a shell: names cannot turn into commands.
    pub fn start(&self, files: &[PathBuf], folder: &Path) -> Result<(), String> {
        let exe = self.path();
        if !exe.is_file() {
            return Err(format!("「{}」のプログラムが見つかりません: {}", self.name, exe.display()));
        }
        // Batch files are run by cmd.exe, which would read names as commands.
        if exe.extension().is_some_and(|e| e.eq_ignore_ascii_case("bat") || e.eq_ignore_ascii_case("cmd")) {
            return Err("バッチファイル（.bat / .cmd）は、ファイル名がコマンドとして実行される恐れがあるため登録できません".into());
        }
        let mut list = |wide: bool| -> std::io::Result<PathBuf> {
            let t = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map_or(0, |d| d.as_nanos());
            let p = std::env::temp_dir().join(format!("cliotheca-list-{t}.txt"));
            let s: String = files.iter().map(|f| format!("{}\r\n", f.display())).collect();
            let bytes = if wide { std::iter::once(0xfeff).chain(s.encode_utf16()).flat_map(u16::to_le_bytes).collect() } else { s.into_bytes() };
            std::fs::write(&p, bytes)?;
            Ok(p)
        };
        let args = self.arguments(files, folder, &mut list)?;
        // Windows takes 32767 characters, with quotes around some of the arguments.
        if args.iter().map(|a| a.to_string_lossy().encode_utf16().count() + 3).sum::<usize>() + exe.as_os_str().len() > 32_000 {
            return Err(format!("選択が多すぎて「{}」に渡せません（{} 個）。フォルダを選んで開くか、数を減らしてください", self.name, files.len()));
        }
        let at = expand(self.folder.trim());
        let at = if at.is_empty() { folder.to_path_buf() } else { PathBuf::from(at.replace("{folder}", &folder.to_string_lossy())) };
        let mut c = std::process::Command::new(&exe);
        c.args(args).current_dir(&at).stdin(if self.pipe { std::process::Stdio::piped() } else { std::process::Stdio::null() });
        let mut child = c.spawn().map_err(|e| format!("「{}」を起動できません: {e}", self.name))?;
        if let Some(mut i) = child.stdin.take() {
            let bytes: Vec<u8> = files.iter().flat_map(|f| format!("{}?", f.display()).encode_utf16().collect::<Vec<_>>()).flat_map(u16::to_le_bytes).collect();
            // The program may read slowly.
            std::thread::spawn(move || std::io::Write::write_all(&mut i, &bytes));
        }
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn args(a: &str, files: &[&str]) -> Vec<String> {
        let f: Vec<PathBuf> = files.iter().map(PathBuf::from).collect();
        let t = Tool { args: a.into(), ..Default::default() };
        let v = t.arguments(&f, Path::new(r"C:\今 の"), &mut |w| Ok(PathBuf::from(if w { r"T:\w.txt" } else { r"T:\l.txt" })));
        v.unwrap().into_iter().map(|a| a.into_string().unwrap()).collect()
    }

    #[test]
    fn arguments_stay_whole() {
        let f = [r"C:\a b\x & del.png", r"C:\{folder} %PATH%\石.png"];
        assert_eq!(args("-x {files} --end", &f), ["-x", f[0], f[1], "--end"]);
        assert_eq!(args(r#""/items:{files:|}""#, &f), [format!("/items:{}|{}", f[0], f[1])]);
        assert_eq!(args(r#"-d"{folder}" {file} "" @{list} {list16}"#, &f), [r"-dC:\今 の", f[0], "", r"@T:\l.txt", r"T:\w.txt"]);
        assert_eq!(args("{files}", &[]), Vec::<String>::new());
        assert!(Tool { args: "{fiels}".into(), ..Default::default() }.arguments(&[], Path::new(""), &mut |_| unreachable!()).is_err());
    }

    #[test]
    fn environment_and_missing_programs() {
        assert_eq!(expand("100% a%b"), "100% a%b");
        assert_eq!(expand(r"%SystemRoot%\x%no such%y"), format!(r"{}\x%no such%y", std::env::var("SystemRoot").unwrap()));
        let t = Tool { name: "N".into(), exe: r"C:\none\x.exe".into(), ..Default::default() };
        assert!(t.start(&[], Path::new(r"C:\")).unwrap_err().contains("見つかりません"));
    }

    #[test]
    fn conditions() {
        let t = Tool { exts: ".PNG, tga".into(), on: For::Files, min: 1, max: 2, ..Default::default() };
        assert!(t.fits(&[(Kind::Image, "png")]) && t.fits(&[(Kind::Image, "TGA"), (Kind::Image, "png")]));
        assert!(!t.fits(&[]) && !t.fits(&[(Kind::Dir, "")]) && !t.fits(&[(Kind::Mesh, "fbx")]) && !t.fits(&[(Kind::Image, "png"); 3]));
    }

    #[test]
    fn older_menus_get_the_new_commands_once() {
        let old: Menu = serde_json::from_str(r#"{"version":1,"items":["open","copy-path","favorite","-","zip"],"blank":["paste"],"tools":[]}"#).unwrap();
        let m = Menu::renewed(old);
        assert_eq!((m.items.join(" ").as_str(), m.version), ("open open-with copy-path copy-var favorite shelf collect color - zip", 4));
        assert_eq!(m.blank, ["paste"]);
        let two: Menu = serde_json::from_str(r#"{"version":2,"items":["open","favorite"],"blank":["copy-path","-"],"tools":[]}"#).unwrap();
        let two = Menu::renewed(two);
        assert_eq!((two.items.join(" "), two.blank.join(" ")), ("open open-with favorite copy-var".into(), "copy-path copy-var -".into()));
        let mut less = m.clone();
        less.items.retain(|i| i != "color");
        assert_eq!(Menu::renewed(less.clone()), less);
    }

    #[test]
    fn editing_and_lines() {
        let mut m = Menu::default();
        assert!(m.items.iter().chain(&m.blank).all(|i| i == LINE || !m.label(i).contains("不明")));
        let v = shown(&m.items, |i| i == "open" || i == "zip" || i == "unpack");
        assert_eq!(v, ["open", "-", "zip", "unpack"]);
        assert!(shown(&m.items, |_| false).is_empty());
        m.put_tool(Tool { name: "A".into(), ..Default::default() });
        assert_eq!(m.items.iter().position(|i| i == "tool:t1"), m.items.iter().position(|i| i == "tool:powerrename").map(|i| i + 1));
        assert!(m.missing(true).contains(&"tool:t1".to_string()));
        m.put_tool(Tool { id: "t1".into(), name: "B".into(), ..Default::default() });
        assert_eq!(m.label("tool:t1"), "B");
        let back: Menu = serde_json::from_str(&serde_json::to_string(&m).unwrap()).unwrap();
        assert_eq!(back, m);
        m.items.clear();
        m.reset(false);
        assert_eq!(m, back);
        m.remove_tool("t1");
        assert_eq!(m, Menu::default());
    }
}
