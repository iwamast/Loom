use std::path::{Path, PathBuf};
use std::time::SystemTime;

pub struct Entry {
    pub path: PathBuf,
    pub size: u64,
    pub modified: Option<SystemTime>,
}

/// Parallel scan with size + mtime (what an asset DB needs to detect changes).
pub fn scan_parallel(root: &Path) -> Vec<Entry> {
    jwalk::WalkDir::new(root)
        .skip_hidden(false)
        .into_iter()
        .filter_map(|e| e.ok())
        .filter(|e| e.file_type().is_file())
        .filter_map(|e| {
            let m = e.metadata().ok()?;
            Some(Entry { path: e.path(), size: m.len(), modified: m.modified().ok() })
        })
        .collect()
}

/// Single-threaded scan. On Windows DirEntry::metadata needs no extra syscall.
pub fn scan_serial(root: &Path) -> Vec<Entry> {
    let mut out = vec![];
    let mut stack = vec![root.to_path_buf()];
    while let Some(d) = stack.pop() {
        let Ok(rd) = std::fs::read_dir(&d) else { continue };
        for e in rd.flatten() {
            let Ok(m) = e.metadata() else { continue };
            if m.is_dir() {
                stack.push(e.path());
            } else if m.is_file() {
                out.push(Entry { path: e.path(), size: m.len(), modified: m.modified().ok() });
            }
        }
    }
    out
}
