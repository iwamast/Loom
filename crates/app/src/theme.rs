//! The one place that decides how things look: colours, sizes, corners, fonts and scale.
use gpui::*;
use std::cell::Cell;

/// Colours are 0xRRGGBB; sizes are at 100 % scale.
#[derive(Clone)]
pub struct Theme {
    // surfaces
    pub window: u32,
    pub title: u32,
    pub edge: u32,
    pub side: u32,
    pub center: u32,
    pub pane: u32,
    pub pane_edge: u32,
    pub band: u32,
    pub field: u32,
    pub raised: u32,
    pub raised_edge: u32,
    /// The shelf, and the strip of its tabs.
    pub shelf: u32,
    pub shelf_tabs: u32,
    pub hover: u32,
    pub thumb: u32,
    pub preview: u32,
    /// Panels over the window, their border, and what is picked, pressed or written like a key in them.
    pub popup: u32,
    pub popup_edge: u32,
    pub picked: u32,
    pub key: u32,
    pub pill: u32,
    pub pill_edge: u32,
    // text
    pub text: u32,
    pub item: u32,
    pub strong: u32,
    pub dim: u32,
    /// Darkest grey allowed for the smallest text.
    pub faint: u32,
    pub heading: u32,
    // signals
    pub accent: u32,
    pub on_accent: u32,
    pub selected: u32,
    pub focus: u32,
    pub warn: u32,
    // kinds of files, shown only as a thin strip
    pub mesh: u32,
    pub texture: u32,
    pub hda: u32,
    pub sbsar: u32,
    pub other: u32,
    /// Top and bottom of the folder's front, then of its tab.
    pub folder: [u32; 4],
    // corners
    pub r_panel: f32,
    pub r_pane: f32,
    pub r_band: f32,
    pub r_button: f32,
    // rows
    pub side_row: f32,
    pub list_row: f32,
    // text sizes
    pub size: f32,
    pub size_list: f32,
    pub size_small: f32,
    pub size_tiny: f32,
    pub scale: f32,
    pub font: Font,
    pub mono: Font,
}

impl Theme {
    /// Picks the first installed font of each list: none is shipped with the app.
    fn standard(installed: &[String]) -> Self {
        let pick = |names: &[&str]| names.iter().find(|n| installed.iter().any(|i| i == *n)).unwrap_or(names.last().unwrap()).to_string();
        let japanese = pick(&["Noto Sans JP", "Yu Gothic UI"]);
        let face = |name: String| Font { fallbacks: Some(FontFallbacks::from_fonts(vec![japanese.clone()])), ..font(name) };
        Self {
            window: 0x0f0f0f, title: 0x151515, edge: 0x0a0a0a, side: 0x1a1a1a, center: 0x141414,
            pane: 0x1e1e1e, pane_edge: 0x2a2a2a, band: 0x242424, field: 0x161616,
            raised: 0x2a2a2a, raised_edge: 0x383838, shelf: 0x1f1f1f, shelf_tabs: 0x171717, hover: 0x383838, thumb: 0x2e2e2e, preview: 0x232323,
            popup: 0x262626, popup_edge: 0x4a4a4a, picked: 0x3f3f3f, key: 0x333333, pill: 0x303030, pill_edge: 0x484848,
            text: 0xd0d0d0, item: 0xe0e0e0, strong: 0xececec, dim: 0x9a9a9a, faint: 0x909090, heading: 0xc2b291,
            accent: 0x5f7ea3, on_accent: 0x0b0b0b, selected: 0x2d3f55, focus: 0x8ab4f0, warn: 0xe0b050,
            mesh: 0x5f97a8, texture: 0xa86c66, hda: 0xb08a5c, sbsar: 0x8b7ca8, other: 0x4a4a4a,
            folder: [0xa07e4a, 0x937444, 0x8d6f41, 0x80653b],
            r_panel: 8.0, r_pane: 6.0, r_band: 5.0, r_button: 3.0,
            side_row: 24.0, list_row: 26.0,
            size: 13.0, size_list: 12.0, size_small: 11.0, size_tiny: 10.0,
            scale: 1.0,
            font: face(pick(&["Inter", "Segoe UI"])),
            mono: face(pick(&["JetBrains Mono", "Consolas"])),
        }
    }
}

thread_local! {
    static THEME: Cell<Option<&'static Theme>> = const { Cell::new(None) };
}

pub fn init(cx: &App) {
    set(Theme::standard(&cx.text_system().all_font_names()));
}

/// A theme is replaced only when the user changes a setting, so the old one may stay behind.
fn set(t: Theme) {
    THEME.set(Some(Box::leak(Box::new(t))));
}

pub fn th() -> &'static Theme {
    THEME.get().unwrap_or_else(|| {
        set(Theme::standard(&[]));
        THEME.get().unwrap()
    })
}

/// A length at the current scale.
pub fn s(v: f32) -> Pixels {
    px(v * th().scale)
}

/// Top to bottom.
pub fn shade(from: u32, to: u32) -> Background {
    linear_gradient(180.0, linear_color_stop(rgb(from), 0.0), linear_color_stop(rgb(to), 1.0))
}
