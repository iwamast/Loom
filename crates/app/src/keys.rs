//! Keys for commands, and changing them. Only data, nothing about drawing.
use gpui::Keystroke;
use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;

pub struct Command {
    pub id: &'static str,
    pub name: &'static str,
    /// Empty for none.
    pub key: &'static str,
    /// It does nothing to the selected files, so it works wherever the keyboard is.
    pub anywhere: bool,
}

const fn c(id: &'static str, name: &'static str, key: &'static str, anywhere: bool) -> Command {
    Command { id, name, key, anywhere }
}

/// The commands whose keys can be changed, in groups.
pub const GROUPS: [(&str, &[Command]); 5] = [
    ("全体", &[
        c("settings", "設定を開く", "Ctrl+,", true),
        c("help", "「？」の説明を開く（もう一度で次へ）", "F1", true),
    ]),
    ("検索と移動", &[
        c("search-folder", "このフォルダを検索", "Ctrl+F", true),
        c("search-below", "サブフォルダも検索", "Ctrl+Shift+F", true),
        c("search-all", "ライブラリ全体を検索", "Ctrl+K", true),
        c("back", "戻る（ペインごとの履歴）", "Alt+←", true),
        c("forward", "進む", "Alt+→", true),
        c("up", "上のフォルダへ", "Alt+↑", true),
    ]),
    ("タブとペイン", &[
        c("new-tab", "タブを追加", "Ctrl+T", true),
        c("close-tab", "タブを閉じる", "Ctrl+W", true),
        c("split-h", "左右に分割", "Ctrl+Shift+H", true),
        c("split-v", "上下に分割", "Ctrl+Shift+J", true),
        c("apart", "別々のタブに分ける", "", true),
        c("close-pane", "ペインを閉じる", "Ctrl+Shift+W", true),
        c("other-pane", "もう一方のペインへ", "F6", true),
    ]),
    ("アセット", &[
        c("quick", "クイックルック", "Space", false),
        c("rename", "名前を変更", "F2", false),
        c("new-folder", "新しいフォルダー", "Ctrl+Shift+N", false),
        c("copy-path", "パスをコピー", "Ctrl+Shift+C", false),
        c("copy-var", "変数つきパスをコピー", "Ctrl+Shift+E", false),
        c("favorite", "お気に入りに追加／外す", "Ctrl+D", false),
        c("tag", "タグを追加", "T", false),
        c("shelf", "シェルフに追加", "", false),
        c("collect", "コレクションに追加", "", false),
        c("pack", "チャンネルをパック", "", false),
        c("to-copy", "もう一方のペインにコピー", "Alt+C", false),
        c("to-move", "もう一方のペインに移動", "Alt+M", false),
        c("into-new", "新しいフォルダに移動", "", false),
        c("reveal", "エクスプローラーで表示", "", false),
        c("properties", "プロパティ", "Alt+Enter", false),
        c("terminal", "ターミナルで開く", "", false),
    ]),
    ("表示", &[
        c("tiles", "タイル表示", "Ctrl+1", true),
        c("list", "リスト表示", "Ctrl+2", true),
        c("larger", "サムネイルを大きく", "Ctrl+↑", true),
        c("smaller", "サムネイルを小さく", "Ctrl+↓", true),
        c("fold-set", "テクスチャのセットを展開／たたむ", "Ctrl+E", false),
        c("sets", "テクスチャをセットにまとめる／まとめない", "", true),
        c("sort", "並び順を選ぶ", "Ctrl+Shift+O", true),
        c("filters", "フィルタを出す／隠す", "Ctrl+Shift+L", true),
        c("refresh", "最新の状態に更新", "F5", true),
        c("star", "開いているフォルダをお気に入りに追加／外す", "Ctrl+Shift+D", true),
    ]),
];

/// Always the same, so that nobody gets stuck: what it does, and its keys.
pub const FIXED: [(&str, &str); 14] = [
    ("選択を移動", "↑ ↓ ← →"),
    ("開く", "Enter"),
    ("やめる・閉じる・選択を解除", "Esc"),
    ("コピー／切り取り／貼り付け", "Ctrl+C Ctrl+X Ctrl+V"),
    ("元に戻す", "Ctrl+Z"),
    ("やり直し", "Ctrl+Y Ctrl+Shift+Z"),
    ("すべて選択", "Ctrl+A"),
    ("削除（ごみ箱へ）、登録を外す", "Delete"),
    ("上のフォルダへ", "Backspace"),
    ("右クリックメニュー", "Shift+F10 Menu"),
    ("サイドバー、シェルフ、ファイルを行き来", "Tab Shift+Tab"),
    ("サイドバーの欄・お気に入りを並べ替え", "Alt+↑ Alt+↓"),
    ("シェルフの項目を並べ替え", "Alt+← Alt+→"),
    ("欄やフォルダを開く・たたむ", "← → Space"),
];

/// Never given to a command: the basics above, and what Windows itself uses.
const TAKEN: &str = "↑ ↓ ← → Shift+↑ Shift+↓ Shift+← Shift+→ Enter Esc Ctrl+C Ctrl+X Ctrl+V Ctrl+Z Ctrl+Y Ctrl+Shift+Z Ctrl+A Delete Shift+Delete Backspace Shift+F10 F10 Menu Tab Shift+Tab Ctrl+Tab Ctrl+Shift+Tab \
    Alt+Tab Alt+Esc Alt+F4 Alt+Space Ctrl+Esc Ctrl+Shift+Esc Ctrl+Alt+Delete Shift+Space Shift+Enter";

pub fn commands() -> impl Iterator<Item = &'static Command> {
    GROUPS.iter().flat_map(|g| g.1)
}

pub fn command(id: &str) -> Option<&'static Command> {
    commands().find(|c| c.id == id)
}

/// How a key is written, or nothing for one that cannot stand for a command by itself.
pub fn written(k: &Keystroke) -> Option<String> {
    let m = &k.modifiers;
    if m.platform || m.function {
        return None;
    }
    let key = match k.key.as_str() {
        "" | "control" | "ctrl" | "shift" | "alt" | "platform" | "win" | "function" | "capslock" | "numlock" | "process" | "kana" | "convert" | "nonconvert" => return None,
        "left" => "←".into(),
        "right" => "→".into(),
        "up" => "↑".into(),
        "down" => "↓".into(),
        "escape" => "Esc".into(),
        "pageup" => "PageUp".into(),
        "pagedown" => "PageDown".into(),
        // `space`, `delete`, `f2` and letters.
        x => x.chars().take(1).flat_map(char::to_uppercase).chain(x.chars().skip(1)).collect::<String>(),
    };
    Some([(m.control, "Ctrl+"), (m.alt, "Alt+"), (m.shift, "Shift+")].iter().filter(|x| x.0).map(|x| x.1).collect::<String>() + &key)
}

/// Only what differs from the first keys. Empty for a command without a key.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(transparent)]
pub struct Keys(BTreeMap<String, String>);

#[derive(Debug, PartialEq)]
pub enum Refused {
    Basic,
    /// By this command.
    Used(&'static str),
}

impl Keys {
    pub fn of(&self, id: &str) -> &str {
        match (self.0.get(id), command(id)) {
            (Some(k), Some(_)) => k,
            (None, Some(c)) => {
                // A new command gives way to what the user has chosen before.
                if self.0.iter().any(|(o, k)| !k.is_empty() && k == c.key && command(o).is_some()) { "" } else { c.key }
            }
            _ => "",
        }
    }

    pub fn find(&self, k: &Keystroke) -> Option<&'static Command> {
        let k = written(k)?;
        self.at(&k)
    }

    fn at(&self, key: &str) -> Option<&'static Command> {
        if key.is_empty() || TAKEN.split_whitespace().any(|t| t == key) {
            return None; // written into the file by hand
        }
        commands().find(|c| self.of(c.id) == key)
    }

    pub fn changed(&self, id: &str) -> bool {
        command(id).is_some_and(|c| self.of(id) != c.key)
    }

    pub fn check(&self, id: &str, key: &str) -> Result<(), Refused> {
        if TAKEN.split_whitespace().any(|t| t == key) {
            return Err(Refused::Basic);
        }
        match self.at(key).filter(|c| c.id != id) {
            Some(c) => Err(Refused::Used(c.id)),
            None => Ok(()),
        }
    }

    /// The command that had the key goes without one.
    pub fn set(&mut self, id: &str, key: &str) {
        let Some(c) = command(id) else { return };
        if !key.is_empty() {
            if let Some(o) = self.at(key).filter(|o| o.id != id) {
                self.0.insert(o.id.into(), String::new());
            }
        }
        if key == c.key { self.0.remove(id) } else { self.0.insert(id.into(), key.into()) };
    }

    pub fn reset(&mut self) {
        self.0.clear();
    }

    /// `help` with the key behind it.
    pub fn hint(&self, help: &str, id: &str) -> String {
        let k = self.of(id);
        if k.is_empty() { help.into() } else { format!("{help}（{k}）") }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    // gpui exports a macro of the same name.
    use core::prelude::v1::test;

    fn k(s: &'static str) -> Keystroke {
        Keystroke::parse(s).unwrap()
    }

    #[test]
    fn first_keys_do_not_clash() {
        let mut seen = std::collections::HashSet::new();
        for c in commands() {
            assert!(c.key.is_empty() || seen.insert(c.key), "{}", c.key);
            assert_eq!(Keys::default().check(c.id, c.key), Ok(()), "{}", c.id);
        }
        for f in FIXED {
            for key in f.1.split(' ') {
                assert!(TAKEN.split_whitespace().any(|t| t == key) || ["Space", "Alt+↑", "Alt+↓", "Alt+←", "Alt+→"].contains(&key), "{key}");
            }
        }
    }

    #[test]
    fn keys_are_written_as_they_are_shown() {
        for (a, b) in [("ctrl-shift-c", "Ctrl+Shift+C"), ("alt-left", "Alt+←"), ("ctrl-,", "Ctrl+,"), ("space", "Space"), ("f2", "F2"), ("t", "T"), ("ctrl-あ", "Ctrl+あ")] {
            assert_eq!(written(&k(a)).as_deref(), Some(b));
        }
        assert_eq!(written(&k("cmd-c")), None);
        assert_eq!(Keys::default().find(&k("ctrl-shift-f")).unwrap().id, "search-below");
        assert!(Keys::default().find(&k("ctrl-c")).is_none());
    }

    #[test]
    fn changing_keys() {
        let mut m = Keys::default();
        assert_eq!(m.check("back", "Ctrl+C"), Err(Refused::Basic));
        assert_eq!(m.check("back", "Esc"), Err(Refused::Basic));
        assert_eq!(m.check("back", "Ctrl+D"), Err(Refused::Used("favorite")));
        m.set("back", "Ctrl+D");
        assert_eq!((m.of("back"), m.of("favorite"), m.find(&k("alt-left")).is_none()), ("Ctrl+D", "", true));
        assert!(m.changed("back") && m.changed("favorite") && !m.changed("tag"));
        let text = serde_json::to_string(&m).unwrap();
        assert_eq!(serde_json::from_str::<Keys>(&text).unwrap(), m);
        // Back to the first key, which takes it from where it went.
        m.set("favorite", "Ctrl+D");
        assert_eq!((m.of("back"), m.of("favorite")), ("", "Ctrl+D"));
        m.set("back", "Alt+←");
        assert_eq!(m, Keys::default());
        // By hand: basics stay basics, and unknown commands do no harm.
        let odd: Keys = serde_json::from_str(r#"{"back":"Ctrl+C","gone":"Ctrl+K","tag":"Ctrl+F"}"#).unwrap();
        assert!(odd.find(&k("ctrl-c")).is_none() && odd.find(&k("ctrl-k")).unwrap().id == "search-all" && odd.find(&k("ctrl-f")).unwrap().id == "tag");
    }
}
