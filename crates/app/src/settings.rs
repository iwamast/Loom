//! Choices of the user that hold for all projects (`settings.json`). Only data, nothing about drawing.
use crate::keys::Keys;
use loom_catalog::{Base, Seen, load_config, save_config};
use serde::{Deserialize, Serialize};

const FILE: &str = "settings.json";

/// Ids that are not known, as from a newer version, count as the first choice.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Look {
    pub tint: String,
    pub accent: u32,
    /// The window's background goes from one shade to another, and the side bar lets it through.
    pub gradient: bool,
    /// Which of the colours of `theme::SCENES` it has then; without one it goes with the tint.
    pub scene: String,
    /// The pane being worked in has a frame instead of a line on top.
    pub frame: bool,
    pub corners: String,
    pub font: String,
    pub scale: u32,
    pub density: String,
}

/// How many colours are remembered.
pub const USED: usize = 10;

pub const ACCENT: u32 = 0x5f7ea3;

impl Default for Look {
    fn default() -> Self {
        Self { tint: "gray".into(), accent: ACCENT, gradient: false, scene: String::new(), frame: false, corners: "medium".into(), font: "default".into(), scale: 100, density: "standard".into() }
    }
}

/// What each folder has of its own; the rest is the same for all.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Remember {
    pub size: bool,
    pub view: bool,
    pub columns: bool,
    pub sort: bool,
    pub filters: bool,
}

impl Default for Remember {
    fn default() -> Self {
        Self { size: true, view: true, columns: true, sort: true, filters: true }
    }
}

impl Remember {
    pub fn has(&self, s: Seen) -> bool {
        match s {
            Seen::Size => self.size,
            Seen::View => self.view,
            Seen::Columns => self.columns,
            Seen::Sort => self.sort,
            Seen::Filters => self.filters,
        }
    }

    pub fn flip(&mut self, s: Seen) {
        let b = match s {
            Seen::Size => &mut self.size,
            Seen::View => &mut self.view,
            Seen::Columns => &mut self.columns,
            Seen::Sort => &mut self.sort,
            Seen::Filters => &mut self.filters,
        };
        *b = !*b;
    }
}

/// Id, name, and whether it is in the bar below the files.
pub const PARTS: [(&str, &str, bool); 13] = [
    ("back", "戻る", false),
    ("forward", "進む", false),
    ("up", "上へ", false),
    ("path", "パス欄", false),
    ("star", "お気に入り", false),
    ("filter", "フィルタ", false),
    ("split-h", "左右に分割", false),
    ("split-v", "上下に分割", false),
    ("apart", "別々のタブに分ける", false),
    ("close", "ペインを閉じる", false),
    ("sets", "テクスチャをまとめる", true),
    ("view", "表示の切り替え", true),
    ("size", "サムネイルのサイズ", true),
];

/// The tools of a pane, in the user's order.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Bars {
    pub top: Vec<String>,
    pub bottom: Vec<String>,
    pub off: Vec<String>,
}

impl Default for Bars {
    fn default() -> Self {
        let of = |low| PARTS.iter().filter(|p| p.2 == low).map(|p| p.0.to_string()).collect();
        Self { top: of(false), bottom: of(true), off: vec![] }
    }
}

impl Bars {
    pub fn row(&mut self, low: bool) -> &mut Vec<String> {
        if low { &mut self.bottom } else { &mut self.top }
    }

    /// Every part once and where it belongs. What is not named at all, being new, is shown.
    fn tidy(&mut self) {
        let mut seen = std::collections::HashSet::new();
        for (row, low) in [(&mut self.top, Some(false)), (&mut self.bottom, Some(true)), (&mut self.off, None)] {
            row.retain(|x| PARTS.iter().any(|p| p.0 == x && low.is_none_or(|l| l == p.2) && (low.is_some() || x != "path")) && seen.insert(x.clone()));
        }
        for p in PARTS.iter().filter(|p| !seen.contains(p.0)) {
            // After the one that comes before it in the first order.
            let row = self.row(p.2);
            let at = PARTS.iter().take_while(|o| o.0 != p.0).filter_map(|o| row.iter().position(|x| x == o.0)).max().map_or(0, |i| i + 1);
            row.insert(at, p.0.into());
        }
    }

    pub fn put(&mut self, id: &str, to: usize) {
        let Some(p) = PARTS.iter().find(|p| p.0 == id) else { return };
        self.off.retain(|x| x != id);
        let row = self.row(p.2);
        let from = row.iter().position(|x| x == id);
        row.retain(|x| x != id);
        // `to` counts with the part still in its old place.
        let to = if from.is_some_and(|f| f < to) { to - 1 } else { to };
        row.insert(to.min(row.len()), id.into());
    }

    pub fn take(&mut self, id: &str) {
        if id != "path" && !self.off.iter().any(|x| x == id) {
            self.top.retain(|x| x != id);
            self.bottom.retain(|x| x != id);
            self.off.push(id.into());
        }
    }
}

#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Settings {
    pub look: Look,
    pub bars: Bars,
    pub remember: Remember,
    /// Folders of the tree can be put in an order by hand.
    pub tree_order: bool,
    /// The tree is not unfolded down to the folder that is open.
    pub tree_still: bool,
    pub keys: Keys,
    pub list: ListLook,
    /// Hidden files and folders are shown.
    pub hidden: bool,
    /// Models are drawn without their materials.
    pub gray_models: bool,
    /// What closing the window does: "hide", "quit", or the user is asked.
    pub closing: String,
    /// Extensions of the filters that the user changed.
    pub kinds: crate::filter::Exts,
    /// Colours that the user made, the last one first.
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub used: Vec<u32>,
    #[serde(skip)]
    base: Base,
}

/// What files show about themselves where nothing else is said. Empty until the user changes it.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct ListLook {
    /// All columns from left to right, with those that are not shown.
    pub order: Vec<String>,
    pub shown: Vec<String>,
    /// Widths that the user has changed.
    #[serde(skip_serializing_if = "std::collections::BTreeMap::is_empty")]
    pub widths: std::collections::BTreeMap<String, f32>,
    /// Below the names of tiles.
    pub tile: String,
}

impl Settings {
    pub fn use_color(&mut self, c: u32) {
        self.used.retain(|x| *x != c);
        self.used.insert(0, c);
        self.used.truncate(USED);
    }

    /// A message when the file could not be used; a copy of it is kept.
    pub fn load() -> (Self, Option<String>) {
        let (mut s, note): (Self, _) = match load_config(FILE) {
            Ok(s) => (s.unwrap_or_default(), None),
            Err(e) => {
                // The next change writes a new file.
                if let Ok(d) = loom_catalog::config_dir() {
                    let _ = std::fs::copy(d.join(FILE), d.join("settings.broken.json"));
                }
                (Self::default(), Some(format!("アプリの設定を読めないため、初期状態で表示します（元のファイルは settings.broken.json に残しました）: {e:#}")))
            }
        };
        s.base = Base::of(&s);
        s.bars.tidy();
        s.look.scale = s.look.scale.clamp(80, 150);
        (s, note)
    }

    /// Only what was changed here; what another window has changed since is taken over.
    pub fn save(&mut self) -> anyhow::Result<()> {
        let mut base = std::mem::take(&mut self.base);
        let r = save_config(FILE, self, &mut base);
        self.base = base;
        r
    }

    /// What another window has made of it.
    pub fn news(&self) -> Option<Self> {
        self.base.is_old::<Self>(FILE).then(Self::load).and_then(|(s, e)| e.is_none().then_some(s))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn colours_used_last() {
        let mut s = Settings::default();
        (1..=11).chain([5]).for_each(|c| s.use_color(c));
        assert_eq!(s.used, [5, 11, 10, 9, 8, 7, 6, 4, 3, 2]);
    }

    #[test]
    fn bars_stay_whole() {
        let mut b: Bars = serde_json::from_str(r#"{"top":["filter","path","filter","view","new thing","back"],"bottom":[],"off":["path","size","up"]}"#).unwrap();
        b.tidy();
        assert_eq!(b.top.join(" "), "filter path back forward star split-h split-v apart close");
        assert_eq!((b.bottom.join(" "), b.off.join(" ")), ("sets view".into(), "size up".into()));
        let mut b = Bars::default();
        b.tidy();
        assert_eq!(b, Bars::default());
        b.put("back", 3);
        assert_eq!(b.top[..4].join(" "), "forward up back path");
        b.put("back", 0);
        assert_eq!(b, Bars::default());
        b.take("path");
        b.take("filter");
        b.take("filter");
        assert_eq!((b.off.join(" "), b.top.len()), ("filter".into(), 9));
        b.put("filter", 5);
        assert_eq!(b, Bars::default());
    }
}
