//! Changing files: rename, move, copy, recycle, zip and unzip, each with a way back.
//! Nothing here deletes a user's file for good or writes over one.
pub mod archive;
pub mod bin;
pub mod clip;
pub mod fresh;
pub mod ops;
pub mod win;

pub use ops::{Answer, Choice, Clash, Failure, Host, Mode, Outcome, Step, check_name, gather, new_folder, recycle, rename, rename_all, transfer, undo};

/// What `loom-helper menu` reads: where to show Explorer's menu, and for what.
#[derive(serde::Serialize, serde::Deserialize)]
pub struct MenuAsk {
    pub x: i32,
    pub y: i32,
    pub folder: std::path::PathBuf,
    /// Empty for the menu of the folder's empty area.
    pub paths: Vec<std::path::PathBuf>,
    /// Everything there is, as with Shift.
    pub more: bool,
}

/// Before each line of `loom-helper menu-list`: other programs run in it, and may write there too.
pub const REPLY: &str = "loom:";

/// What `loom-helper menu-list` reads after a `MenuAsk`, one in a line.
#[derive(Debug, PartialEq, serde::Serialize, serde::Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum WinAsk {
    /// The entries of the menu that these places lead to.
    Open(Vec<usize>),
    /// Does what the entry at the last of these places says.
    Run(Vec<usize>),
    /// The same for one known from before: what its program calls it, and its names from the top.
    Find(String, Vec<String>),
}

#[derive(Debug, PartialEq, serde::Serialize, serde::Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum WinSay {
    Rows(Vec<usize>, Vec<WinRow>),
    /// It is being done.
    Chosen,
    Error(String),
}

/// An entry of Explorer's menu. Its number there is another one each time, so it is known by its place, or by its word and name.
#[derive(Clone, Debug, Default, PartialEq, serde::Serialize, serde::Deserialize)]
#[serde(default)]
pub struct WinRow {
    /// Empty for a line, and for what draws itself.
    pub name: String,
    /// What the program that brought it calls it. Many have nothing here.
    pub verb: String,
    pub off: bool,
    pub tick: bool,
    /// It leads to more.
    pub sub: bool,
    pub line: bool,
}
