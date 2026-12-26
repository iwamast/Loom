//! Changing files: rename, move, copy, recycle, zip and unzip, each with a way back.
//! Nothing here deletes a user's file for good or writes over one.
pub mod archive;
pub mod bin;
pub mod ops;
pub mod win;

pub use ops::{Answer, Choice, Clash, Failure, Host, Mode, Outcome, Step, check_name, new_folder, recycle, rename, transfer, undo};
