//! What the context menus hold, and starting other programs from them. Only data, nothing about drawing.
use clio_catalog::{Base, Kind, config_dir, load_config, save_config};
use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;
use std::ffi::OsString;
use std::path::{Path, PathBuf};

const FILE: &str = "menus.json";
/// Of versions before the menus were apart. It is only read, so such a version still finds what it wrote.
const OLD_FILE: &str = "menu.json";
const VERSION: u32 = 6;
pub const LINE: &str = "-";
/// Entries of Windows' own menu: what the program calls it, `|`, and its name with those of the menus above it.
pub const WIN: &str = "win:";
pub const STEP: &str = " › ";

/// Id, name, and the key unless it can be changed (`keys::GROUPS`).
pub const COMMANDS: &[(&str, &str, &str)] = &[
    ("open", "開く", "Enter"),
    ("open-tab", "新しいタブで開く", ""),
    ("open-split", "分割ペインで開く", ""),
    ("quick", "クイックルック", ""),
    ("open-with", "プログラムから開く", ""),
    ("pack", "チャンネルをパック…", ""),
    ("goto", "ファイルの場所を開く", ""),
    ("goto-tab", "ファイルの場所を新しいタブで開く", ""),
    ("cut", "切り取り", "Ctrl+X"),
    ("copy", "コピー", "Ctrl+C"),
    ("paste", "貼り付け", "Ctrl+V"),
    ("rename", "名前の変更", ""),
    ("delete", "削除（ごみ箱へ）", "Delete"),
    ("tag", "タグを追加…", ""),
    ("favorite", "お気に入りに追加", ""),
    ("shelf", "シェルフに追加", ""),
    ("collect", "コレクションに追加", ""),
    ("color", "フォルダの色とアイコン…", ""),
    ("copy-path", "パスをコピー", ""),
    ("copy-var", "変数つきパスをコピー", ""),
    ("to-copy", "もう一方のペインにコピー", ""),
    ("to-move", "もう一方のペインに移動", ""),
    ("into-new", "新しいフォルダに移動", ""),
    ("into-project", "プロジェクトにコピー…", ""),
    ("new-folder", "新しいフォルダ", ""),
    ("find-here", "このフォルダ内を検索", ""),
    ("zip", "zip に圧縮", ""),
    ("unpack", "フォルダを作って解凍", ""),
    ("unpack-here", "ここに解凍", ""),
    ("undo", "元に戻す", "Ctrl+Z"),
    ("redo", "やり直し", "Ctrl+Y"),
    ("view", "表示", ""),
    ("sort", "並べ替え", ""),
    ("refresh", "最新の状態に更新", ""),
    ("select-all", "すべて選択", "Ctrl+A"),
    ("tag-filter", "このタグを検索", ""),
    ("tag-name", "タグの名前を変更・統合…", ""),
    ("label", "表示名を変更", ""),
    ("unfavorite", "お気に入りから外す", ""),
    ("name", "コレクションの名前を変更", ""),
    ("drop", "コレクションを削除", ""),
    ("terminal", "ターミナルで開く", ""),
    ("reveal", "エクスプローラーで表示", ""),
    ("more", "その他のオプション", ""),
    ("windows", "Windows の右クリックメニューを表示", ""),
    ("properties", "プロパティ", ""),
    ("drop-root", "外部フォルダの登録を外す", ""),
];

/// Where a menu opens. Each has an order of its own.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Scene {
    File,
    Folder,
    Blank,
    Many,
    Outside,
    Found,
    Side,
}

/// Name in the file, name for the user, the row of icons, the entries, and those that are hidden at first.
const SCENES: [(Scene, &str, &str, &str, &str, &str); 7] = [
    (Scene::File, "file", "ファイル", "cut copy rename delete",
        "open quick open-with pack - tag favorite shelf collect - copy-path copy-var - to-copy to-move into-new - zip unpack unpack-here - reveal more properties",
        "paste terminal"),
    (Scene::Folder, "folder", "フォルダ", "cut copy rename delete",
        "open open-tab open-split - new-folder paste find-here - favorite shelf color - copy-path copy-var - to-copy to-move into-new - zip - reveal more properties",
        "tag terminal"),
    (Scene::Blank, "blank", "空白", "",
        "new-folder paste - undo redo - view sort refresh - select-all - copy-path copy-var - favorite shelf - reveal more properties",
        "terminal find-here"),
    (Scene::Many, "many", "複数選択", "cut copy rename delete",
        "open pack - tag shelf collect - copy-path copy-var - to-copy to-move into-new - zip unpack unpack-here - reveal more properties",
        "favorite quick color"),
    (Scene::Outside, "outside", "外部フォルダ", "cut copy rename delete",
        "open open-tab open-split quick open-with pack - into-project - favorite shelf - copy-path - to-copy to-move - zip unpack - reveal more properties - drop-root",
        "new-folder paste into-new unpack-here find-here terminal"),
    (Scene::Found, "found", "検索結果", "cut copy rename delete",
        "open quick open-with pack - goto goto-tab - tag favorite shelf collect - copy-path copy-var - to-copy to-move - reveal more properties",
        "open-tab open-split zip unpack unpack-here into-new color terminal"),
    (Scene::Side, "side", "サイドバー", "",
        "open-tab open-split - tag-filter tag-name - label unfavorite - favorite shelf color - new-folder paste rename - name drop - copy-path copy-var - reveal more properties",
        "goto cut copy delete zip terminal find-here"),
];

impl Scene {
    pub const ALL: [Self; 7] = [Self::File, Self::Folder, Self::Blank, Self::Many, Self::Outside, Self::Found, Self::Side];

    fn row(self) -> &'static (Self, &'static str, &'static str, &'static str, &'static str, &'static str) {
        SCENES.iter().find(|s| s.0 == self).unwrap()
    }

    pub fn key(self) -> &'static str {
        self.row().1
    }

    pub fn title(self) -> &'static str {
        self.row().2
    }

    /// Whether the menu begins with a row of icons.
    pub fn has_icons(self) -> bool {
        !self.row().3.is_empty()
    }

    /// Every command that can be in it.
    fn commands(self) -> impl Iterator<Item = &'static str> {
        let r = self.row();
        [r.3, r.4, r.5].into_iter().flat_map(|s| s.split_whitespace()).filter(|i| *i != LINE)
    }
}

/// The picture of a command that can stand in the row of icons.
pub fn icon_of(id: &str) -> Option<&'static str> {
    Some(match id {
        "cut" => "cut",
        "copy" => "copy",
        "paste" => "paste",
        "rename" => "rename",
        "delete" => "trash",
        "tag" => "tag",
        "favorite" => "star",
        _ => return None,
    })
}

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

/// A line of a menu: the id of a command, `tool:` and an id, `win:`, a line, or several of them under a name.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(untagged)]
pub enum Item {
    One(String),
    Group { group: String, items: Vec<String> },
}

impl Item {
    fn is(&self, id: &str) -> bool {
        matches!(self, Self::One(i) if i == id)
    }
}

/// One menu.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Set {
    pub icons: Vec<String>,
    pub items: Vec<Item>,
    /// What lies in "その他のオプション", before the entries of Windows.
    pub more: Vec<String>,
}

/// A list of a menu, as the settings show them.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Part {
    Icons,
    Items,
    More,
    /// The group at this place of the entries.
    Group(usize),
}

impl Set {
    fn first(s: Scene) -> Self {
        let v = |s: &str| s.split_whitespace().map(str::to_string).collect::<Vec<_>>();
        Self { icons: v(s.row().3), items: v(s.row().4).into_iter().map(Item::One).collect(), more: vec![] }
    }

    pub fn has(&self, id: &str) -> bool {
        self.icons.iter().chain(&self.more).any(|i| i == id) || self.items.iter().any(|i| match i {
            Item::One(i) => i == id,
            Item::Group { items, .. } => items.iter().any(|i| i == id),
        })
    }

    pub fn drop_all(&mut self, id: &str) {
        self.icons.retain(|i| i != id);
        self.more.retain(|i| i != id);
        self.items.retain(|i| !i.is(id));
        for i in &mut self.items {
            if let Item::Group { items, .. } = i {
                items.retain(|i| i != id);
            }
        }
    }

    /// Behind the first of these that is there, or first of all.
    fn add_after(&mut self, id: &str, after: &[&str]) {
        if !self.has(id) {
            let at = after.iter().find_map(|a| self.items.iter().position(|i| i.is(a))).map_or(0, |i| i + 1);
            self.items.insert(at, Item::One(id.into()));
        }
    }

    /// Above "エクスプローラーで表示", or last.
    fn add_tool(&mut self, id: String) {
        if !self.has(&id) {
            let at = self.items.iter().position(|i| i.is("reveal")).unwrap_or(self.items.len());
            self.items.insert(at, Item::One(id));
        }
    }

    pub fn len(&self, p: Part) -> usize {
        match p {
            Part::Icons => self.icons.len(),
            Part::Items => self.items.len(),
            Part::More => self.more.len(),
            Part::Group(g) => if let Some(Item::Group { items, .. }) = self.items.get(g) { items.len() } else { 0 },
        }
    }

    pub fn take(&mut self, p: Part, i: usize) -> Option<Item> {
        let v = match p {
            Part::Items => return (i < self.items.len()).then(|| self.items.remove(i)),
            Part::Icons => &mut self.icons,
            Part::More => &mut self.more,
            Part::Group(g) => if let Some(Item::Group { items, .. }) = self.items.get_mut(g) { items } else { return None },
        };
        (i < v.len()).then(|| Item::One(v.remove(i)))
    }

    /// Whether it can be there: no groups in groups, and in the row of icons only what has one.
    pub fn takes(&self, p: Part, i: &Item) -> bool {
        match (p, i) {
            (Part::Items, _) => true,
            (Part::Icons, Item::One(i)) => icon_of(i).is_some(),
            (Part::More, i) if i.is("more") => false,
            (Part::More, Item::One(_)) => true,
            (Part::Group(g), Item::One(i)) => i != "more" && matches!(self.items.get(g), Some(Item::Group { .. })),
            (_, Item::Group { .. }) => false,
        }
    }

    pub fn put(&mut self, p: Part, at: usize, i: Item) {
        let v = match (p, &i) {
            (Part::Items, _) => {
                let at = at.min(self.items.len());
                return self.items.insert(at, i);
            }
            (Part::Icons, _) => &mut self.icons,
            (Part::More, _) => &mut self.more,
            (Part::Group(g), _) => if let Some(Item::Group { items, .. }) = self.items.get_mut(g) { items } else { return },
        };
        if let Item::One(i) = i {
            v.insert(at.min(v.len()), i);
        }
    }

    /// To before the entry that is at `to` now. Where it is afterwards.
    pub fn shift(&mut self, from: (Part, usize), to: (Part, usize)) -> Option<(Part, usize)> {
        let i = match from.0 {
            Part::Items => self.items.get(from.1)?.clone(),
            Part::Icons => Item::One(self.icons.get(from.1)?.clone()),
            Part::More => Item::One(self.more.get(from.1)?.clone()),
            Part::Group(g) => if let Some(Item::Group { items, .. }) = self.items.get(g) { Item::One(items.get(from.1)?.clone()) } else { return None },
        };
        if !self.takes(to.0, &i) {
            return None;
        }
        let (mut part, mut at) = to;
        // The groups are counted by their place, which may change.
        match (from.0, part) {
            (a, b) if a == b => at -= usize::from(from.1 < at),
            (Part::Items, Part::Group(g)) => part = Part::Group(g - usize::from(from.1 < g)),
            _ => {}
        }
        self.take(from.0, from.1);
        at = at.min(self.len(part));
        self.put(part, at, i);
        Some((part, at))
    }
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Menu {
    pub version: u32,
    scenes: BTreeMap<String, Set>,
    /// For things on the shelf. The user does not put it in order.
    pub shelf: Vec<String>,
    pub tools: Vec<Tool>,
    #[serde(skip)]
    base: Base,
}

/// Up to version 4 there was one menu for files and folders, and one for the empty area.
#[derive(Clone, Debug, PartialEq, Deserialize)]
#[serde(default)]
struct Old {
    version: u32,
    items: Vec<String>,
    blank: Vec<String>,
    tools: Vec<Tool>,
}

/// Version of the file that brought them, what they come after, and the new commands.
const NEW: [(u32, &str, &[&str]); 3] = [(2, "favorite", &["shelf", "collect", "color"]), (3, "copy-path", &["copy-var"]), (4, "open", &["open-with"])];
const OLD_ITEMS: &str = "open open-with open-tab quick - cut copy paste copy-path copy-var - rename tool:bru tool:powerrename delete - zip unpack unpack-here - favorite shelf collect color - reveal windows";
const OLD_BLANK: &str = "new-folder paste - undo redo - select-all copy-path copy-var - reveal windows";
const SHELF: &str = "open open-with pack open-tab quick - copy paste copy-path copy-var - zip unpack unpack-here - favorite collect color - reveal windows";

const POWER_RENAME: &str = r"PowerToys\WinUI3Apps\PowerToys.PowerRename.exe";

/// What was in every menu up to version 4.
fn old_tools() -> Vec<Tool> {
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

fn words(s: &str) -> Vec<String> {
    s.split_whitespace().map(str::to_string).collect()
}

impl Default for Old {
    fn default() -> Self {
        Self { version: 0, items: words(OLD_ITEMS), blank: words(OLD_BLANK), tools: old_tools() }
    }
}

impl Old {
    /// Gets the commands that came after it was written.
    fn renewed(mut self) -> Self {
        for (_, after, new) in NEW.iter().filter(|n| n.0 > self.version) {
            for (list, all) in [(&mut self.items, true), (&mut self.blank, false)] {
                let at = list.iter().position(|i| i == after);
                // The menu of the empty area gets them only beside what they belong to.
                let Some(at) = at.map(|i| i + 1).or(all.then_some(list.len())) else { continue };
                let new: Vec<String> = new.iter().filter(|n| !list.iter().any(|i| i == *n)).map(|n| n.to_string()).collect();
                list.splice(at..at, new);
            }
        }
        self
    }

    /// The user's order and what they took out, with what is new since then beside its neighbours.
    fn set(&self, s: Scene) -> Set {
        let (list, was) = if s == Scene::Blank { (&self.blank, OLD_BLANK) } else { (&self.items, OLD_ITEMS) };
        let (first, was) = (Set::first(s), words(was));
        let tools = list.iter().filter(|i| i.starts_with("tool:"));
        if list.iter().filter(|i| !i.starts_with("tool:")).eq(was.iter().filter(|i| !i.starts_with("tool:"))) {
            // Never put in order: the new order, and the tools.
            let mut set = first;
            tools.for_each(|t| set.add_tool(t.clone()));
            return set;
        }
        let now = |i: &String| if i == "windows" { "more".to_string() } else { i.clone() };
        let (list, was): (Vec<_>, Vec<_>) = (list.iter().map(now).collect(), was.iter().map(now).collect());
        let icons = first.icons.iter().filter(|i| list.contains(i) || !was.contains(i)).cloned().collect();
        let known: Vec<&String> = first.items.iter().filter_map(|i| if let Item::One(i) = i { Some(i) } else { None }).collect();
        let mut v: Vec<String> = list.iter().filter(|i| *i == LINE || i.starts_with("tool:") || known.contains(i)).cloned().collect();
        for (n, id) in known.iter().enumerate() {
            if **id != LINE && !v.contains(id) && !was.contains(id) {
                let at = known[..n].iter().rev().filter(|i| ***i != LINE).find_map(|b| v.iter().position(|i| i == *b)).map_or(0, |i| i + 1);
                v.insert(at, id.to_string());
            }
        }
        Set { icons, items: v.into_iter().map(Item::One).collect(), more: vec![] }
    }
}

impl From<Old> for Menu {
    fn from(o: Old) -> Self {
        let o = o.renewed();
        let scenes = Scene::ALL.into_iter().map(|s| (s.key().to_string(), o.set(s))).collect();
        let mut m = Self { version: VERSION, scenes, shelf: o.items, tools: o.tools, base: Base::default() };
        m.renew_shelf();
        m
    }
}

impl Default for Menu {
    fn default() -> Self {
        Self { version: VERSION, scenes: Scene::ALL.into_iter().map(|s| (s.key().to_string(), Set::first(s))).collect(), shelf: words(SHELF), tools: vec![], base: Base::default() }
    }
}

/// Of a command whose key is always the same.
pub fn fixed_key(id: &str) -> &'static str {
    COMMANDS.iter().find(|c| c.0 == id).map_or("", |c| c.2)
}

/// What an entry of Windows is called: its own word for it, and its names from the top.
pub fn win_parts(entry: &str) -> Option<(&str, &str)> {
    entry.strip_prefix(WIN)?.split_once('|')
}

impl Menu {
    /// A message when the file could not be used; it is left as it is until something is changed.
    pub fn load() -> (Self, Option<String>) {
        let why = |e| Some(format!("右クリックメニューの設定を読めないため、初期状態で表示します: {e:#}"));
        match load_config::<Self>(FILE) {
            Ok(Some(mut m)) => {
                m.base = Base::of(&m);
                m.fill();
                m.renew();
                return (m, None);
            }
            Ok(None) => {}
            Err(e) => return (Self::default(), why(e)),
        }
        let mut m = match load_config::<Old>(OLD_FILE) {
            Ok(Some(o)) => o.into(),
            // Who has used an older version had these two in the menu without a file that says so.
            Ok(None) if config_dir().is_ok_and(|d| d.join("layout.json").is_file()) => {
                let mut m = Self::from(Old { version: 4, ..Default::default() });
                for t in old_tools().iter().filter(|t| !t.path().is_file()) {
                    m.remove_tool(&t.id);
                }
                m
            }
            Ok(None) => Self::default(),
            Err(e) => return (Self::default(), why(e)),
        };
        // Written right away: next time it cannot be told any more who is new here.
        let r = m.save();
        (m, r.err().map(|e| format!("右クリックメニューの設定を保存できません: {e:#}")))
    }

    /// Only what was changed here; what another window has changed since is taken over.
    pub fn save(&mut self) -> anyhow::Result<()> {
        let mut base = std::mem::take(&mut self.base);
        let r = save_config(FILE, self, &mut base);
        self.base = base;
        self.fill();
        r
    }

    /// What came after the file was written, beside what it belongs to.
    fn renew(&mut self) {
        if self.version >= VERSION {
            return;
        }
        self.version = VERSION;
        for s in [Scene::File, Scene::Many, Scene::Outside, Scene::Found] {
            self.set_mut(s).add_after("pack", &["open-with", "open"]);
        }
        self.renew_shelf();
    }

    fn renew_shelf(&mut self) {
        if !self.shelf.iter().any(|i| i == "pack") {
            let at = self.shelf.iter().position(|i| i == "open-with").map_or(self.shelf.len(), |i| i + 1);
            self.shelf.insert(at, "pack".into());
        }
    }

    /// A file of another version may lack some.
    fn fill(&mut self) {
        for s in Scene::ALL {
            self.scenes.entry(s.key().into()).or_insert_with(|| Set::first(s));
        }
    }

    /// What another window has made of it.
    pub fn news(&self) -> Option<Self> {
        self.base.is_old::<Self>(FILE).then(Self::load).and_then(|(m, e)| e.is_none().then_some(m))
    }

    pub fn set(&self, s: Scene) -> &Set {
        &self.scenes[s.key()]
    }

    pub fn set_mut(&mut self, s: Scene) -> &mut Set {
        self.scenes.entry(s.key().into()).or_insert_with(|| Set::first(s))
    }

    pub fn tool(&self, entry: &str) -> Option<&Tool> {
        let id = entry.strip_prefix("tool:")?;
        self.tools.iter().find(|t| t.id == id)
    }

    pub fn label(&self, entry: &str) -> String {
        if let Some(c) = COMMANDS.iter().find(|c| c.0 == entry) {
            return c.1.into();
        }
        if let Some((_, n)) = win_parts(entry) {
            return n.into();
        }
        self.tool(entry).map_or_else(|| format!("（不明: {entry}）"), |t| t.name.clone())
    }

    /// What is not shown in a menu but could be.
    pub fn hidden(&self, s: Scene) -> Vec<String> {
        let (set, tools) = (self.set(s), self.tools.iter().map(|t| format!("tool:{}", t.id)));
        s.commands().map(str::to_string).chain(tools).filter(|c| !set.has(c)).collect()
    }

    /// Shows it again: at the end, or in the row of icons where its place is there.
    pub fn show(&mut self, s: Scene, id: &str) {
        let icons = s.row().3.split_whitespace().any(|i| i == id);
        let set = self.set_mut(s);
        if !set.has(id) {
            let p = if icons { Part::Icons } else { Part::Items };
            set.put(p, usize::MAX, Item::One(id.into()));
        }
    }

    /// Replaces the tool of the same id, or adds it to this menu and to the shelf's.
    pub fn put_tool(&mut self, mut t: Tool, s: Scene) {
        if t.id.is_empty() {
            t.id = (1..).map(|n| format!("t{n}")).find(|i| !self.tools.iter().any(|t| t.id == *i)).unwrap();
            let id = format!("tool:{}", t.id);
            self.set_mut(s).add_tool(id.clone());
            let at = self.shelf.iter().position(|i| i == "reveal").unwrap_or(self.shelf.len());
            self.shelf.insert(at, id);
        }
        match self.tools.iter_mut().find(|o| o.id == t.id) {
            Some(o) => *o = t,
            None => self.tools.push(t),
        }
    }

    /// The first order of one menu again. Tools that were in it stay.
    pub fn reset(&mut self, s: Scene) {
        let mut d = Set::first(s);
        for t in self.tools.iter().map(|t| format!("tool:{}", t.id)).filter(|t| self.set(s).has(t)) {
            d.add_tool(t);
        }
        *self.set_mut(s) = d;
    }

    /// An entry of Windows into the first list, above those that lead to the rest, or out of the menu.
    pub fn pin(&mut self, s: Scene, entry: &str, on: bool) {
        let set = self.set_mut(s);
        set.drop_all(entry);
        if on {
            let at = set.items.iter().position(|i| i.is("more")).unwrap_or(set.items.len());
            set.items.insert(at, Item::One(entry.into()));
        }
    }

    pub fn remove_tool(&mut self, id: &str) {
        self.tools.retain(|t| t.id != id);
        let entry = format!("tool:{id}");
        self.scenes.values_mut().for_each(|s| s.drop_all(&entry));
        self.shelf.retain(|i| *i != entry);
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

    fn text(s: &Set) -> String {
        let v: Vec<String> = s.items.iter().map(|i| match i {
            Item::One(i) => i.clone(),
            Item::Group { group, items } => format!("{group}[{}]", items.join(" ")),
        }).collect();
        v.join(" ")
    }

    fn old(version: u32, items: &str, blank: &str) -> Menu {
        Old { version, items: words(items), blank: words(blank), tools: old_tools() }.into()
    }

    #[test]
    fn a_menu_that_was_never_changed_gets_the_new_order_and_keeps_its_tools() {
        // As the first version wrote it.
        let v1 = r#"{"version":1,"items":["open","open-tab","quick","-","cut","copy","paste","copy-path","-","rename","tool:bru","tool:powerrename","delete","-","zip","unpack","unpack-here","-","favorite","-","reveal","windows"],
            "blank":["new-folder","paste","-","undo","redo","-","select-all","copy-path","-","reveal","windows"],"tools":[{"id":"bru","name":"B","exe":"b.exe"},{"id":"powerrename","name":"P","exe":"p.exe","pipe":true}]}"#;
        let m: Menu = serde_json::from_str::<Old>(v1).unwrap().into();
        for s in Scene::ALL {
            let (new, set) = (Set::first(s), m.set(s));
            let more = if s == Scene::Blank { "" } else { "tool:bru tool:powerrename " };
            assert_eq!(text(set), text(&new).replace("reveal", &format!("{more}reveal")), "{s:?}");
            assert_eq!(set.icons, new.icons);
        }
        assert!(m.tools.len() == 2 && m.tools[1].pipe && m.shelf.contains(&"tool:bru".to_string()));
        assert_eq!(m.hidden(Scene::Blank), ["terminal", "find-here", "tool:bru", "tool:powerrename"]);
    }

    #[test]
    fn an_order_of_the_users_own_is_kept() {
        // Zip first, nothing about paths and no cutting; `open-with` was taken out.
        let m = old(4, "zip open - copy rename delete tool:bru - favorite quick reveal windows", "paste - reveal windows");
        let f = m.set(Scene::File);
        assert_eq!(text(f), "zip open - tool:bru - favorite to-copy to-move into-new quick pack tag reveal more properties");
        assert_eq!(f.icons, ["copy", "rename", "delete"]);
        assert!(["cut", "open-with", "copy-path", "tool:powerrename"].iter().all(|i| m.hidden(Scene::File).contains(&i.to_string())));
        assert!(text(m.set(Scene::Blank)).starts_with("paste"));
    }

    #[test]
    fn what_came_later_is_put_beside_its_neighbours() {
        // As version 5 wrote it, with an order of ones own.
        let v5 = r#"{"version":5,"scenes":{"file":{"items":["quick","open-with","-","open","reveal"]},"many":{"items":["open","copy-path"]},"found":{"items":["reveal"]}},"shelf":["open","open-with","quick"],"tools":[]}"#;
        let mut m: Menu = serde_json::from_str(v5).unwrap();
        m.fill();
        m.renew();
        assert_eq!([Scene::File, Scene::Many, Scene::Found].map(|s| text(m.set(s))), ["quick open-with pack - open reveal", "open pack copy-path", "pack reveal"]);
        assert!(m.set(Scene::Outside).has("pack") && !m.set(Scene::Folder).has("pack") && m.shelf == ["open", "open-with", "pack", "quick"]);
        // Once it was taken out it stays out.
        m.set_mut(Scene::File).drop_all("pack");
        m.renew();
        assert!(!m.set(Scene::File).has("pack"));
    }

    #[test]
    fn who_is_new_gets_no_tools() {
        let m = Menu::default();
        assert!(m.tools.is_empty() && !m.shelf.iter().any(|i| i.starts_with("tool:")));
        for s in Scene::ALL {
            assert!(s.commands().all(|i| !m.label(i).contains("不明")), "{s:?}");
            assert_eq!(m.hidden(s), words(s.row().5));
        }
    }

    #[test]
    fn editing_and_lines() {
        let mut m = Menu::default();
        let v = shown(&words("open open-with - copy - zip unpack reveal -"), |i| i == "open" || i == "zip" || i == "unpack");
        assert_eq!(v, ["open", "-", "zip", "unpack"]);
        assert!(shown(&words(SHELF), |_| false).is_empty());
        m.put_tool(Tool { name: "A".into(), ..Default::default() }, Scene::Folder);
        assert!(text(m.set(Scene::Folder)).ends_with("- tool:t1 reveal more properties"));
        assert!(m.hidden(Scene::File).contains(&"tool:t1".to_string()));
        m.put_tool(Tool { id: "t1".into(), name: "B".into(), ..Default::default() }, Scene::File);
        assert_eq!(m.label("tool:t1"), "B");
        // Hiding, showing, groups.
        let s = m.set_mut(Scene::File);
        assert_eq!(s.take(Part::Items, 0), Some(Item::One("open".into())));
        s.put(Part::Items, 0, Item::Group { group: "G".into(), items: vec![] });
        assert_eq!(s.shift((Part::Items, 1), (Part::Group(0), 0)), Some((Part::Group(0), 0)));
        assert_eq!(s.shift((Part::Items, 1), (Part::Items, 0)), Some((Part::Items, 0)));
        assert_eq!(s.shift((Part::Items, 0), (Part::Group(1), 9)), Some((Part::Group(0), 1)));
        assert!(text(s).starts_with("G[quick open-with] pack - tag"), "{}", text(s));
        assert!(s.shift((Part::Items, 0), (Part::Group(0), 0)).is_none() && s.shift((Part::Group(0), 0), (Part::Icons, 0)).is_none());
        assert_eq!(s.shift((Part::Icons, 0), (Part::More, 0)), Some((Part::More, 0)));
        m.show(Scene::File, "open");
        assert!(text(m.set(Scene::File)).ends_with("properties open"));
        m.set_mut(Scene::File).take(Part::More, 0);
        m.show(Scene::File, "cut");
        assert_eq!(m.set(Scene::File).icons, ["copy", "rename", "delete", "cut"]);
        let back: Menu = serde_json::from_str(&serde_json::to_string(&m).unwrap()).unwrap();
        assert_eq!(back, m);
        // The first order again, one menu at a time. The tools stay.
        m.reset(Scene::File);
        m.reset(Scene::Folder);
        assert!(m.set(Scene::Folder).has("tool:t1") && *m.set(Scene::File) == Set::first(Scene::File));
        m.remove_tool("t1");
        assert_eq!(m, Menu::default());
        assert_eq!(win_parts("win:git|A › B"), Some(("git", "A › B")));
    }
}
