//! Projects, per-user data locations, and the file catalog (SQLite cache + live diffing).
mod catalog;
mod kept;
mod marks;
mod project;

pub use catalog::{Catalog, Delta, Entry, Kind, Meta, ThumbState, look, watch};
pub use kept::{Collection, Collections, Cond, External, Folders, Kept, Look, MyFilter, MyFilters, Place, Rule, ShelfItem, ShelfTab, Shelves, Store, shift};
pub use marks::{Done, Favorite, Marks, Retag, Trail};
pub use project::{Layout, PanePref, TabPref, Prefs, Project, Recent, SavedWindow, Scope, SharedConfig, SortKey, ViewMode, data_roots, config_dir, load_config, outside, save_config};

/// Stable across runs and Rust versions, unlike `DefaultHasher`.
pub(crate) fn fnv1a(parts: &[&[u8]]) -> u64 {
    let mut h = 0xcbf29ce484222325u64;
    for p in parts {
        for b in p.iter().chain(&[0]) {
            h = (h ^ *b as u64).wrapping_mul(0x100000001b3);
        }
    }
    h
}
