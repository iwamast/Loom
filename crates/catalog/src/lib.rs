//! Projects, per-user data locations, and the file catalog (SQLite cache + live diffing).
mod catalog;
mod home;
mod ignore;
mod kept;
mod marks;
mod project;
mod sets;
mod watching;
mod whereabouts;
mod moved;

pub use catalog::{Catalog, Delta, Dress, Entry, Kind, Meta, ONLINE, ThumbState, entry_at, hides_all, look};
pub use watching::watch;
pub use moved::{Arrival, Choice, Handed, Heir, arrive, heirs, moved_to, note, weigh};
pub use home::{Cache, caches, copy_home, drop_cache_of, first_place, places, target, use_home};
pub use kept::{BAR, Excluded, GAP, ROOT, Seen, View, is_bar, is_program, Collection, Collections, Cond, External, Folders, Kept, Look, MyFilter, MyFilters, Place, Rule, ShelfItem, ShelfTab, Shelves, Space, Spaces, UeFilters, Opened, Visit, Store, shift};
pub use marks::{Done, Favorite, Marks, Retag, Trail};
pub use sets::{EndRow, Ends, Holds, Kin, Part, Source, doubled, first_table, read_ends, sources, with_end};
pub use project::{folder_name, is_key_of, name_at, Layout, PanePref, TabPref, Prefs, Project, ShelfPane, Recent, SavedWindow, Scope, ModelLight, SHARED, SharedConfig, SortKey, ViewMode, save_light, save_ends, save_shared, save_ue_project, change_named, named, shared_file, UePref, valid_variable, data_roots, config_dir, load_config, outside, save_config, use_data_dir, Base};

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
