//! Reading textures and meshes, shared by the thumbnail worker and the viewer.
pub mod anim;
pub mod film;
pub mod geo;
mod iff;
pub mod ink;
pub mod inside;
pub mod mesh;
pub mod model;
pub mod pack;
pub mod places;
pub mod pdf;
pub mod psd;
pub mod roles;
mod sgi;
pub mod tangent;
pub mod tex;
pub mod text;
pub mod tones;
use std::path::Path;

/// The name without its end, of which Houdini's packed files have two.
pub fn stem(p: &Path) -> String {
    let s = p.file_stem().unwrap_or_default().to_string_lossy();
    let n = s.len().saturating_sub(5);
    if geo::is_geo(p) && s.get(n..).is_some_and(|e| e.eq_ignore_ascii_case(".bgeo")) { s[..n].into() } else { s.into_owned() }
}

pub fn is_mesh(p: &Path) -> bool {
    p.extension().is_some_and(|e| e.eq_ignore_ascii_case("fbx") || e.eq_ignore_ascii_case("obj")) || geo::is_geo(p)
}

/// Sharing violation (32), lock violation (33) or access denied (5) while another program writes.
pub fn is_busy(e: &anyhow::Error) -> bool {
    e.chain().any(|c| {
        let io = c.downcast_ref::<std::io::Error>();
        io.and_then(|e| e.raw_os_error()).is_some_and(|c| matches!(c, 5 | 32 | 33))
    }) || e.to_string().contains("os error 32")
}
