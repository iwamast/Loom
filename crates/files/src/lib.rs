//! Changing files: rename, move, copy, recycle, zip and unzip, each with a way back.
//! Nothing here deletes a user's file for good or writes over one.
pub mod archive;
pub mod bin;
pub mod clip;
pub mod ops;
pub mod win;

pub use ops::{Answer, Choice, Clash, Failure, Host, Mode, Outcome, Step, check_name, new_folder, recycle, rename, transfer, undo};

/// What `clio-helper menu` reads: where to show Explorer's menu, and for what.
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
