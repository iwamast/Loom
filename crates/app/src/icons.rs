//! Line icons on a 24-unit grid, drawn in the text colour of the element that uses them.
use crate::theme::s;
use gpui::*;
use std::borrow::Cow;
use std::sync::{Arc, OnceLock};

const ICONS: &[(&str, &str, &str)] = &[
    ("search", "2", r#"<circle cx="11" cy="11" r="7"/><path d="M20 20l-4-4"/>"#),
    ("back", "2", r#"<path d="M19 12H5M12 5l-7 7 7 7"/>"#),
    ("forward", "2", r#"<path d="M5 12h14M12 5l7 7-7 7"/>"#),
    ("split-h", "2", r#"<rect x="3" y="4" width="18" height="16" rx="1"/><path d="M12 4v16"/>"#),
    ("apart", "2", r#"<path d="M9 5H3v14h6zM21 5h-6v14h6z"/>"#),
    ("split-v", "2", r#"<rect x="3" y="4" width="18" height="16" rx="1"/><path d="M3 12h18"/>"#),
    ("pin", "2", r#"<path d="M8 3h8l-1 7 4 4H5l4-4zM12 14v7"/>"#),
    ("spaces", "2", r#"<path d="M3 9h18v11H3zM6 6h12M9 3h6"/>"#),
    ("plus", "2.2", r#"<path d="M12 5v14M5 12h14"/>"#),
    ("up", "2", r#"<path d="M12 19V5M5 12l7-7 7 7"/>"#),
    ("pack", "1.8", r#"<path d="M3 5h5M3 12h5M3 19h5"/><path d="M8 5c4 0 3 7 6 7M8 12h6M8 19c4 0 3-7 6-7"/><rect x="14" y="8" width="7" height="8" rx="1"/>"#),
    ("filter", "2", r#"<path d="M3 5h18l-7 8v6l-4-2v-4z"/>"#),
    ("sort", "2", r#"<path d="M7 4v16M3 16l4 4 4-4M13 6h8M13 11h6M13 16h4"/>"#),
    ("grid", "2", r#"<rect x="3" y="3" width="7" height="7"/><rect x="14" y="3" width="7" height="7"/><rect x="3" y="14" width="7" height="7"/><rect x="14" y="14" width="7" height="7"/>"#),
    ("list", "2", r#"<path d="M8 6h13M8 12h13M8 18h13M3 6h1M3 12h1M3 18h1"/>"#),
    ("small", "2.5", r#"<rect x="4" y="4" width="16" height="16" rx="2"/>"#),
    ("large", "2", r#"<rect x="3" y="3" width="18" height="18" rx="2"/>"#),
    ("fold", "2", r#"<path d="M13 6l6 6-6 6M5 6l6 6-6 6"/>"#),
    ("unfold", "2", r#"<path d="M11 6l-6 6 6 6M19 6l-6 6 6 6"/>"#),
    ("boxes", "2", r#"<rect x="3" y="3" width="7" height="7" rx="1"/><rect x="14" y="3" width="7" height="7" rx="1"/><rect x="3" y="14" width="7" height="7" rx="1"/><rect x="14" y="14" width="7" height="7" rx="1"/>"#),
    ("auto", "2", r#"<path d="M13 3L5 14h6l-1 7 8-11h-6z"/>"#),
    ("cloud", "2", r#"<path d="M7 18a4.500 4.500 0 0 1-.5-8.970 5.500 5.500 0 0 1 10.700-1.030A4.500 4.500 0 0 1 17 18z"/>"#),
    ("sliders", "2", r#"<path d="M4 6h10M18 6h2M4 12h4M12 12h8M4 18h12"/><circle cx="16" cy="6" r="2"/><circle cx="10" cy="12" r="2"/><circle cx="18" cy="18" r="2"/>"#),
    ("undo", "2", r#"<path d="M3 7v6h6"/><path d="M4 13a9 9 0 1 0 2.500-6.500L3 10"/>"#),
    ("gear", "1.8", r#"<path d="M18.9 10.1L21.9 10.3L21.9 13.7L18.9 13.9L18.3 15.5L20.2 17.8L17.8 20.2L15.5 18.3L13.9 18.9L13.7 21.9L10.3 21.9L10.1 18.9L8.5 18.3L6.2 20.2L3.8 17.8L5.7 15.5L5.1 13.9L2.1 13.7L2.1 10.3L5.1 10.1L5.7 8.5L3.8 6.2L6.2 3.8L8.5 5.7L10.1 5.1L10.3 2.1L13.7 2.1L13.9 5.1L15.5 5.7L17.8 3.8L20.2 6.2L18.3 8.5z"/><circle cx="12" cy="12" r="3"/>"#),
    ("sphere", "1.8", r#"<circle cx="12" cy="12" r="9"/><path d="M12 3c-3 5-3 9 0 11.500 3 2 6 2.500 8.500.500M12 14.500c-2 3-4.500 4.500-7 4"/>"#),
    ("layers", "2.2", r#"<path d="M12 3l9 5-9 5-9-5zM3 13l9 5 9-5"/>"#),
    ("tag", "2", r#"<path d="M3 12V4h8l10 10-8 8z"/><circle cx="7.5" cy="8" r="1.5"/>"#),
    ("file", "2", r#"<path d="M6 3h8l5 5v13H6zM14 3v5h5"/>"#),
    ("folder", "0", r#"<path fill="black" d="M2 6a2 2 0 0 1 2-2h5l2 2h9a2 2 0 0 1 2 2v10a2 2 0 0 1-2 2H4a2 2 0 0 1-2-2z"/>"#),
    ("folder-line", "2", r#"<path d="M3 7a2 2 0 0 1 2-2h4l2 2h8a2 2 0 0 1 2 2v8a2 2 0 0 1-2 2H5a2 2 0 0 1-2-2z"/>"#),
    ("folders", "2", r#"<path d="M3 5h6l2 2h4M3 5v13h6M9 12h12M9 18h12"/>"#),
    ("library", "2", r#"<ellipse cx="12" cy="6" rx="8" ry="3"/><path d="M4 6v12c0 1.7 3.6 3 8 3s8-1.3 8-3V6M4 12c0 1.7 3.6 3 8 3s8-1.3 8-3"/>"#),
    ("star", "2", r#"<path d="M12 3l2.8 5.7 6.2.9-4.5 4.4 1.1 6.2L12 17.300l-5.600 2.900 1.100-6.200L3 9.600l6.200-.9z"/>"#),
    ("star-on", "2", r#"<path fill="black" d="M12 3l2.800 5.700 6.200.9-4.500 4.400 1.100 6.200L12 17.300l-5.600 2.900 1.100-6.200L3 9.600l6.200-.9z"/>"#),
    ("cut", "2", r#"<circle cx="6" cy="18" r="3"/><circle cx="18" cy="18" r="3"/><path d="M8 16L18 3M16 16L6 3"/>"#),
    ("copy", "2", r#"<rect x="8" y="8" width="12" height="13" rx="1.5"/><path d="M16 8V4.500A1.500 1.500 0 0 0 14.500 3h-9A1.500 1.500 0 0 0 4 4.500v10A1.500 1.500 0 0 0 5.500 16H8"/>"#),
    ("paste", "2", r#"<path d="M9 4H6a1.500 1.500 0 0 0-1.500 1.500v14A1.500 1.500 0 0 0 6 21h12a1.500 1.500 0 0 0 1.500-1.500v-14A1.500 1.500 0 0 0 18 4h-3"/><rect x="9" y="2.500" width="6" height="4" rx="1"/>"#),
    ("rename", "2", r#"<path d="M10 7H3v10h7M17 7h4v10h-4M10.500 3.500h6M10.500 20.500h6M13.500 3.500v17"/>"#),
    ("trash", "2", r#"<path d="M4 6h16M9 6V3.500h6V6M6 6l1 15h10l1-15M10 10v7M14 10v7"/>"#),
    ("close", "2", r#"<path d="M5 5l14 14M19 5L5 19"/>"#),
    ("empty", "1.5", r#"<rect x="3" y="3" width="7" height="7" rx="1"/><rect x="14" y="3" width="7" height="7" rx="1"/><rect x="3" y="14" width="7" height="7" rx="1"/><path d="M14 17.5h7M17.500 14v7"/>"#),
    ("minimize", "1.6", r#"<path d="M4 12h16"/>"#),
    ("maximize", "1.6", r#"<rect x="4.500" y="4.500" width="15" height="15"/>"#),
    ("restore", "1.6", r#"<rect x="4" y="8" width="12" height="12"/><path d="M8 8V4h12v12h-4"/>"#),
    ("play", "0", r#"<path fill="black" d="M7 4l13 8-13 8z"/>"#),
    ("pause", "0", r#"<path fill="black" d="M6 4h4.5v16H6zM13.500 4H18v16h-4.500z"/>"#),
    ("frame-back", "0", r#"<path fill="black" d="M5 5h2.500v14H5zM19 5v14L9 12z"/>"#),
    ("frame-next", "0", r#"<path fill="black" d="M16.500 5H19v14h-2.500zM5 5l10 7-10 7z"/>"#),
    ("loop", "2", r#"<path d="M17 2l4 4-4 4M3 11V9a3 3 0 0 1 3-3h15M7 22l-4-4 4-4M21 13v2a3 3 0 0 1-3 3H3"/>"#),
    ("panel", "2", r#"<rect x="3" y="4" width="18" height="16" rx="1.5"/><path d="M15 4v16"/>"#),
    ("left", "2.5", r#"<path d="M15 5l-7 7 7 7"/>"#),
    ("right", "2.5", r#"<path d="M9 5l7 7-7 7"/>"#),
    ("down", "2.5", r#"<path d="M5 9l7 7 7-7"/>"#),
];

pub struct Icons;

impl AssetSource for Icons {
    fn load(&self, path: &str) -> anyhow::Result<Option<Cow<'static, [u8]>>> {
        Ok(ICONS.iter().find(|i| i.0 == path).map(|(_, width, body)| {
            let head = format!(r#"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 24 24" fill="none" stroke="black" stroke-width="{width}" stroke-linecap="round" stroke-linejoin="round">"#);
            Cow::Owned(format!("{head}{body}</svg>").into_bytes())
        }))
    }

    fn list(&self, _: &str) -> anyhow::Result<Vec<SharedString>> {
        Ok(vec![])
    }
}

/// The icon of the program, `size` wide before scaling.
pub fn logo(size: f32, window: &Window) -> Img {
    static ALL: OnceLock<Vec<(u32, Arc<RenderImage>)>> = OnceLock::new();
    let all = ALL.get_or_init(|| drawings(include_bytes!("../assets/loom.ico")));
    let size = s(size);
    let n = (f32::from(size) * window.scale_factor()).round() as u32;
    img(all.iter().find(|i| i.0 >= n).or(all.last()).expect("no icon").1.clone()).size(size)
}

/// Each size in the file by itself, from small to large: one that fits is sharper than a large one made smaller.
fn drawings(ico: &[u8]) -> Vec<(u32, Arc<RenderImage>)> {
    let number = |at: usize| u32::from_le_bytes(ico[at..at + 4].try_into().unwrap()) as usize;
    (0..ico[4] as usize).map(|i| {
        let entry = 6 + i * 16;
        let (len, at) = (number(entry + 8), number(entry + 12));
        // A file with only this one.
        let one = [&[0, 0, 1, 0, 1, 0], &ico[entry..entry + 12], &22u32.to_le_bytes(), &ico[at..at + len]].concat();
        let mut p = image::load_from_memory_with_format(&one, image::ImageFormat::Ico).expect("a broken icon").into_rgba8();
        // Blue first, as GPUI wants it.
        p.pixels_mut().for_each(|p| p.0.swap(0, 2));
        (p.width(), Arc::new(RenderImage::new(smallvec::smallvec![image::Frame::new(p)])))
    }).collect()
}

/// The group of everything that shows by another ground that it is pointed at.
pub const LIT: &str = "lit";

pub trait Quiet: InteractiveElement + Styled + Sized {
    /// Text or a sign that is lighter while what it is in is pointed at: the ground is lighter then, too.
    fn quiet(self, color: u32) -> Self {
        let t = crate::theme::th();
        let d = self.text_color(rgb(color));
        if color == t.dim || color == t.faint { d.group_hover(LIT, |x| x.text_color(rgb(t.dim_on))) } else { d }
    }
}

impl<T: InteractiveElement + Styled> Quiet for T {}

pub fn icon(name: &'static str, size: f32, color: u32) -> Svg {
    debug_assert!(ICONS.iter().any(|i| i.0 == name), "{name}");
    svg().path(name).size(crate::theme::s(size)).flex_none().quiet(color)
}

#[cfg(test)]
mod tests {
    #[test]
    fn the_icon_has_a_drawing_for_each_size() {
        let all = super::drawings(include_bytes!("../assets/loom.ico"));
        assert_eq!(all.iter().map(|i| i.0).collect::<Vec<_>>(), [16, 20, 24, 28, 32, 40, 48, 60, 64, 96, 128, 256]);
    }
}
