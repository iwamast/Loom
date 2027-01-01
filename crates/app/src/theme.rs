//! The one place that decides how things look: colours, sizes, corners, fonts and scale.
use crate::settings::{ACCENT, Look};
use gpui::*;
use std::cell::{Cell, RefCell};

/// Id, name, hue and saturation that greys get. How bright they are stays.
pub const TINTS: [(&str, &str, f32, f32); 8] = [
    ("gray", "グレー", 220.0, 0.0), ("bluegray", "ブルーグレー", 215.0, 0.13), ("navy", "ネイビー", 225.0, 0.24), ("teal", "ティール", 180.0, 0.15),
    ("green", "グリーン", 140.0, 0.13), ("purple", "パープル", 270.0, 0.15), ("rose", "ローズ", 340.0, 0.14), ("brown", "ブラウン", 30.0, 0.15),
];

pub const ACCENTS: [(u32, &str); 10] = [
    (ACCENT, "ブルー"), (0x3b82d6, "ビビッドブルー"), (0x7b83d8, "インディゴ"), (0x9a6fd0, "パープル"), (0xd0609a, "ピンク"),
    (0xd0585a, "レッド"), (0xd28a3a, "オレンジ"), (0x5d9a63, "グリーン"), (0x3f9a98, "ティール"), (0x8a9099, "グレー"),
];

/// Id, name, and colours: the first one from the left, the second one from the right, both fading into the last one.
/// They were read from pictures that the user gave, with the names that are written there.
pub const SCENES: [(&str, &str, [u32; 3]); 7] = [
    ("tokyo", "Tokyo Midnight", [0xe59654, 0x1f6e6a, 0x0a1114]), ("california", "California Haze", [0xe08266, 0x6a587b, 0x181722]),
    ("paris", "Parisian Dawn", [0xd6a4a8, 0x5e758e, 0x171c24]), ("seoul", "Seoul Afterglow", [0xd47b9e, 0x3a589c, 0x0c1020]),
    ("nordic", "Nordic Winter", [0x9cb8c6, 0x335b5e, 0x0d171c]), ("roman", "Roman Afternoon", [0xd97b54, 0x5e6b47, 0x1c1612]),
    ("ocean", "Ocean Solitude", [0x78b0be, 0x244a73, 0x07111f]),
];

/// The scene that is seen, if any.
pub fn scene(look: &Look) -> Option<[u32; 3]> {
    SCENES.iter().find(|x| look.gradient && x.0 == look.scene).map(|x| x.2)
}

/// Id, name, corners of panes and of panels.
pub const CORNERS: [(&str, &str, f32, f32); 3] = [("small", "小", 3.0, 4.0), ("medium", "中", 6.0, 8.0), ("large", "大", 10.0, 12.0)];

/// Id, name, note, height of rows in the side bar, space above and below in lists.
pub const DENSITIES: [(&str, &str, &str, f32, f32); 3] = [("compact", "コンパクト", "行間を詰める", 22.0, 3.0), ("standard", "標準", "既定", 24.0, 4.0), ("loose", "ゆったり", "行間を広げる", 30.0, 8.0)];

pub const SCALES: [u32; 6] = [80, 90, 100, 110, 125, 150];

/// Id, name, and what Windows may call it. None is shipped with the app.
pub const FONTS: [(&str, &str, &[&str]); 6] = [
    ("default", "Inter／Noto Sans JP", &["Inter", "Segoe UI"]),
    ("noto", "Noto Sans JP", &["Noto Sans JP"]),
    ("biz", "BIZ UDPゴシック", &["BIZ UDPGothic", "BIZ UDPゴシック"]),
    ("mplus", "M PLUS Rounded 1c（丸ゴシック）", &["M PLUS Rounded 1c", "Rounded Mplus 1c"]),
    ("yu", "Yu Gothic UI（Windows 標準）", &["Yu Gothic UI"]),
    ("meiryo", "Meiryo UI（Windows 標準）", &["Meiryo UI"]),
];

/// Quiet text on what is selected, pointed at or pressed.
const LIT: u32 = 0xc8c8c8;

/// Colours are 0xRRGGBB; sizes are at 100 % scale.
#[derive(Clone)]
pub struct Theme {
    // surfaces
    pub window: u32,
    pub title: u32,
    pub edge: u32,
    pub side: u32,
    /// The details panel.
    pub aside: u32,
    pub center: u32,
    pub pane: u32,
    /// The pane that is not being worked in.
    pub pane_off: u32,
    pub tab: u32,
    pub pane_edge: u32,
    pub band: u32,
    pub field: u32,
    pub raised: u32,
    pub raised_edge: u32,
    pub item_edge: u32,
    pub lost_edge: u32,
    /// A line between things on the shelf, and how wide it is.
    pub bar: u32,
    pub bar_w: f32,
    /// Signs between words, which are no text themselves.
    pub mute: u32,
    pub quick: u32,
    pub logo: u32,
    /// Behind the sign that closes the window.
    pub close: u32,
    pub kind_other: u32,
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
    /// Between the heads of a list.
    pub divider: u32,
    // text
    pub text: u32,
    pub item: u32,
    pub strong: u32,
    pub dim: u32,
    /// Darkest grey allowed for the smallest text.
    pub faint: u32,
    pub heading: u32,
    /// The sign that opens an explanation.
    pub help: u32,
    // signals
    pub accent: u32,
    pub on_accent: u32,
    pub selected: u32,
    /// `dim` and `faint` where something is selected, pointed at or pressed.
    pub dim_on: u32,
    pub faint_on: u32,
    pub focus: u32,
    pub warn: u32,
    /// What cannot be done.
    pub bad: u32,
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
    /// The background of the window from top to bottom, with the middle at 55 %. The side bar and the title let it through.
    pub gradient: Option<[u32; 3]>,
    /// Two colours over that, from the upper corners, and how strong they are there.
    pub glow: Option<([u32; 2], f32)>,
    /// The pane being worked in has a frame.
    pub frame: bool,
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
            window: 0x1b1b1b, title: 0x202020, edge: 0x171717, side: 0x232323, aside: 0x232323, center: 0x1f1f1f,
            pane: 0x2d2d2d, pane_off: 0x2d2d2d, tab: 0x353535, pane_edge: 0x3b3b3b, band: 0x353535, field: 0x202020,
            raised: 0x3b3b3b, raised_edge: 0x4a4a4a, item_edge: 0x454545, lost_edge: 0x7c6c4c, bar: 0x5c5c5c, bar_w: 1.0, mute: 0x7c7c7c, quick: 0x181818, logo: 0xc8c8c8, close: 0xb03030, kind_other: 0x8c8c8c, shelf: 0x2e2e2e, shelf_tabs: 0x212121, hover: 0x4a4a4a, thumb: 0x3f3f3f, preview: 0x343434,
            popup: 0x373737, popup_edge: 0x5c5c5c, picked: 0x515151, key: 0x454545, pill: 0x414141, pill_edge: 0x5a5a5a, divider: 0x8c8c8c,
            text: 0xd0d0d0, item: 0xe0e0e0, strong: 0xececec, dim: 0xb0b0b0, faint: 0xa8a8a8, heading: 0xc2b291, help: 0xa2a2a2,
            accent: 0x5f7ea3, on_accent: 0x0b0b0b, selected: 0x38506c, dim_on: LIT, faint_on: LIT, focus: 0x8ab4f0, warn: 0xe0b050, bad: 0xf07070,
            mesh: 0x5f97a8, texture: 0xa86c66, hda: 0xb08a5c, sbsar: 0x8b7ca8, other: 0x5c5c5c,
            folder: [0xa07e4a, 0x937444, 0x8d6f41, 0x80653b],
            r_panel: 8.0, r_pane: 6.0, r_band: 5.0, r_button: 3.0,
            side_row: 24.0, list_row: 26.0,
            size: 13.0, size_list: 12.0, size_small: 11.0, size_tiny: 10.0,
            scale: 1.0,
            gradient: None,
            glow: None,
            frame: false,
            font: face(pick(&["Inter", "Segoe UI"])),
            mono: face(pick(&["JetBrains Mono", "Consolas"])),
        }
    }

    /// Everything that the user can choose, on top of the first look.
    pub fn of(look: &Look, installed: &[String]) -> Self {
        let mut t = Self::standard(installed);
        let tint = TINTS.iter().find(|x| x.0 == look.tint).unwrap_or(&TINTS[0]);
        let scene = scene(look);
        // A scene brings its own shade of grey, unless the user chose one.
        let (h, own) = match scene {
            Some(c) if tint.3 == 0.0 => (hue(c[2]), 0.12),
            _ => (tint.2, tint.3),
        };
        let sat = if look.gradient && own == 0.0 { 0.07 } else { own };
        let gray = |v: u32| (v & 0xff) as f32 / 255.0;
        for c in [
            &mut t.window, &mut t.title, &mut t.edge, &mut t.side, &mut t.aside, &mut t.center, &mut t.pane, &mut t.pane_off, &mut t.tab, &mut t.pane_edge, &mut t.band, &mut t.field, &mut t.raised, &mut t.raised_edge,
            &mut t.item_edge, &mut t.bar, &mut t.mute, &mut t.quick, &mut t.shelf, &mut t.shelf_tabs, &mut t.hover, &mut t.thumb, &mut t.preview, &mut t.popup, &mut t.popup_edge, &mut t.picked, &mut t.key, &mut t.pill, &mut t.pill_edge, &mut t.divider, &mut t.other,
        ] {
            let lift = if look.gradient && gray(*c) >= gray(0x2e) { 0.05 } else { 0.0 };
            if sat > 0.0 || lift > 0.0 {
                *c = hsl(h, sat, gray(*c) + lift);
            }
        }
        if look.accent != ACCENT {
            t.accent = look.accent;
            // About as bright as for the first one: quiet text has to be read on it.
            t.selected = (37..100).map(|i| mix(look.accent, 0, i as f32 / 100.0)).find(|c| contrast(LIT, *c) >= 4.8).unwrap();
            // From a pale colour of a scene it would be like the gray of the headings.
            if scene.is_some() && (0.08..0.25).contains(&saturation(t.selected)) {
                // Not that much in red, which stands for errors.
                let h = hue(look.accent);
                let sat = if (30.0..330.0).contains(&h) { 0.38 } else { 0.2 };
                t.selected = (10..40).rev().map(|l| hsl(h, sat, l as f32 / 100.0)).find(|c| contrast(LIT, *c) >= 4.8).unwrap();
            }
            t.focus = mix(look.accent, 0xffffff, 0.4);
        }
        if look.gradient {
            let (gh, gs) = if own > 0.0 { (h, own * 0.6 + 0.04) } else { (220.0, 0.1) };
            t.gradient = Some([hsl(gh, gs, 0.16), hsl(gh, gs * 0.8, 0.165), hsl(gh + 150.0, gs, 0.16)]);
            if let Some([a, b, dark]) = scene {
                // As strong as it can be while quiet text is still read on it.
                let most = (0..=70).rev().map(|i| i as f32 / 100.0).find(|k| glows([a, b], *k, dark).iter().all(|c| contrast(QUIET, *c) >= TEXT)).unwrap_or(0.0);
                (t.gradient, t.glow) = (Some([dark; 3]), Some(([a, b], most)));
            }
            (t.pane, t.pane_off, t.aside, t.pane_edge) = (hsl(h, sat, 0.265), hsl(h, sat, 0.25), hsl(h, sat, 0.25), hsl(h, sat, 0.205));
            t.band = mix(t.pane, 0xffffff, 0.05);
            t.tab = t.selected;
        }
        t.frame = look.frame;
        let c = CORNERS.iter().find(|x| x.0 == look.corners).unwrap_or(&CORNERS[1]);
        (t.r_pane, t.r_panel) = (c.2, c.3);
        let d = DENSITIES.iter().find(|x| x.0 == look.density).unwrap_or(&DENSITIES[1]);
        (t.side_row, t.list_row) = (d.3, 18.0 + 2.0 * d.4);
        t.scale = look.scale as f32 / 100.0;
        if let Some(name) = font_of(&look.font, installed).filter(|_| look.font != "default") {
            t.font.family = name.to_string().into();
        }
        t.make_readable();
        t
    }

    /// Where small text lies while nothing is pointed at.
    fn grounds(&self) -> Vec<u32> {
        let mut v = vec![self.window, self.title, self.side, self.aside, self.center, self.pane, self.pane_off, self.band, self.field, self.raised, self.shelf, self.shelf_tabs, self.popup];
        v.extend(self.gradient.into_iter().flatten());
        v.extend(self.glow.iter().zip(&self.gradient).flat_map(|((c, k), g)| glows(*c, *k, g[0])));
        v
    }

    /// Where the signs for explanations are.
    fn help_grounds(&self) -> [u32; 8] {
        [self.pane, self.pane_off, self.band, self.field, self.side, self.aside, self.popup, self.preview]
    }

    /// Lightens text, and signs of the keyboard, until they stand out enough from everything they are drawn on.
    fn make_readable(&mut self) {
        let grounds = self.grounds();
        for c in [&mut self.faint, &mut self.dim, &mut self.heading, &mut self.warn, &mut self.bad] {
            *c = lighten(*c, &grounds, TEXT);
        }
        (self.dim, self.dim_on, self.faint_on) = (lighten(self.dim, &[self.thumb, self.preview], TEXT), LIT, LIT);
        for c in [&mut self.dim_on, &mut self.faint_on, &mut self.text, &mut self.item, &mut self.strong] {
            *c = lighten(*c, &[self.selected, self.hover, self.picked, self.key, self.pill, self.tab], TEXT);
        }
        self.help = lighten(self.help, &self.help_grounds(), TEXT);
        self.focus = lighten(self.focus, &[grounds.as_slice(), &[self.selected, self.hover]].concat(), SIGN);
        if contrast(self.on_accent, self.accent) < TEXT {
            self.on_accent = if contrast(0xffffff, self.accent) > contrast(0, self.accent) { 0xffffff } else { 0 };
        }
    }

    /// The colour of something that lets a gradient through.
    pub fn sheer(&self, solid: u32, shadow: f32) -> Rgba {
        if self.gradient.is_some() { Rgba { r: 0.0, g: 0.0, b: 0.0, a: shadow } } else { rgb(solid) }
    }
}

/// The darkest text that lies on a scene.
const QUIET: u32 = 0xb4b4b4;

/// Least contrast of text, and of lines that tell something (WCAG 2.1, level AA).
const TEXT: f32 = 4.5;
const SIGN: f32 = 3.0;

fn hsl(h: f32, sat: f32, l: f32) -> u32 {
    let a = sat * l.min(1.0 - l);
    let f = |n: f32| {
        let k = (n + h / 30.0) % 12.0;
        ((l - a * (k - 3.0).min(9.0 - k).clamp(-1.0, 1.0)) * 255.0).round() as u32
    };
    f(0.0) << 16 | f(8.0) << 8 | f(4.0)
}

/// In the corners, and where both colours are.
fn glows([a, b]: [u32; 2], k: f32, dark: u32) -> [u32; 3] {
    let left = mix(dark, a, k);
    [left, mix(dark, b, k), mix(left, b, k)]
}

fn saturation(c: u32) -> f32 {
    let [r, g, b] = parts(c).map(|v| v / 255.0);
    let (most, least) = (r.max(g).max(b), r.min(g).min(b));
    let l = (most + least) / 2.0;
    (most - least) / (1.0 - (2.0 * l - 1.0).abs()).max(0.001)
}

fn hue(c: u32) -> f32 {
    let [r, g, b] = parts(c);
    let (most, least) = (r.max(g).max(b), r.min(g).min(b));
    let d = (most - least).max(1.0);
    let h = if most == r { (g - b) / d } else if most == g { (b - r) / d + 2.0 } else { (r - g) / d + 4.0 };
    (h * 60.0).rem_euclid(360.0)
}

fn parts(c: u32) -> [f32; 3] {
    [16, 8, 0].map(|i| ((c >> i) & 0xff) as f32)
}

pub fn mix(a: u32, b: u32, t: f32) -> u32 {
    let (a, b) = (parts(a), parts(b));
    (0..3).fold(0, |v, i| v << 8 | (a[i] * (1.0 - t) + b[i] * t).round() as u32)
}

pub fn contrast(a: u32, b: u32) -> f32 {
    let light = |c| {
        let [r, g, b] = parts(c).map(|v| if v <= 10.3 { v / 255.0 / 12.92 } else { ((v / 255.0 + 0.055) / 1.055).powf(2.4) });
        0.2126 * r + 0.7152 * g + 0.0722 * b + 0.05
    };
    let (a, b) = (light(a), light(b));
    a.max(b) / a.min(b)
}

/// This colour, lighter if need be: thin lines are seen on the panes and on what is selected.
pub fn line(c: u32) -> u32 {
    let t = th();
    lighten(c, &[t.pane, t.side, t.raised, t.selected], SIGN)
}

fn lighten(c: u32, on: &[u32], least: f32) -> u32 {
    (0..=100).map(|i| mix(c, 0xffffff, i as f32 / 100.0)).find(|c| on.iter().all(|b| contrast(*c, *b) >= least)).unwrap_or(0xffffff)
}

fn font_of<'a>(id: &str, installed: &'a [String]) -> Option<&'a str> {
    let names = FONTS.iter().find(|f| f.0 == id)?.2;
    names.iter().find_map(|n| installed.iter().find(|i| i == n)).map(String::as_str)
}

thread_local! {
    static THEME: Cell<Option<&'static Theme>> = const { Cell::new(None) };
    static INSTALLED: RefCell<Vec<String>> = const { RefCell::new(vec![]) };
}

pub fn init(look: &Look, cx: &App) {
    INSTALLED.set(cx.text_system().all_font_names());
    apply(look);
}

pub fn apply(look: &Look) {
    INSTALLED.with_borrow(|i| set(Theme::of(look, i)));
}

/// The font of the signs that Windows itself uses: that of Windows 11, or the one before it.
pub fn symbols() -> Option<&'static str> {
    INSTALLED.with_borrow(|v| ["Segoe Fluent Icons", "Segoe MDL2 Assets"].into_iter().find(|n| v.iter().any(|i| i == n)))
}

/// Name of the font as it is installed here; none if it is not. The first choice always is.
pub fn installed(id: &str) -> Option<String> {
    INSTALLED.with_borrow(|i| font_of(id, i).map(str::to_string)).or_else(|| (id == "default").then(|| th().font.family.to_string()))
}

/// Colours of the window and a pane, to show what a tint looks like.
pub fn swatch(tint: &str) -> (u32, u32) {
    let x = TINTS.iter().find(|x| x.0 == tint).unwrap_or(&TINTS[0]);
    (hsl(x.2, x.3, 0.106), hsl(x.2, x.3, 0.176))
}

/// A theme is replaced only when the user changes a setting, so the old one may stay behind.
fn set(t: Theme) {
    THEME.set(Some(Box::leak(Box::new(t))));
}

pub fn th() -> &'static Theme {
    THEME.get().unwrap_or_else(|| {
        set(Theme::of(&Look::default(), &[]));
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

#[cfg(test)]
mod tests {
    use super::*;
    // gpui exports a macro of the same name.
    use core::prelude::v1::test;

    #[test]
    fn everything_can_be_read_in_every_look() {
        let (mut worst, mut n) = ((99.0f32, String::new()), 0);
        for tint in TINTS {
            for accent in ACCENTS.iter().map(|a| a.0).chain(SCENES.iter().map(|x| x.2[0])) {
                for (gradient, scene) in [(false, ""), (true, "")].into_iter().chain(SCENES.iter().map(|x| (true, x.0))) {
                    let t = Theme::of(&Look { tint: tint.0.into(), accent, gradient, scene: scene.into(), ..Default::default() }, &[]);
                    // One sees the colours.
                    assert!(t.glow.is_none_or(|g| g.1 >= 0.2), "{scene} {:?}", t.glow);
                    let g = t.grounds();
                    let mut check = |what: &str, a: u32, b: &[u32], least: f32| for b in b {
                        let c = contrast(a, *b);
                        n += 1;
                        assert!(c >= least, "{} {accent:06x} {gradient} {scene} {what}: {a:06x} on {b:06x} = {c:.2}", tint.0);
                        if least == TEXT && c < worst.0 {
                            worst = (c, format!("{} {accent:06x} {gradient} {what}", tint.0));
                        }
                    };
                    for (what, c) in [("text", t.text), ("item", t.item), ("strong", t.strong), ("dim", t.dim), ("faint", t.faint), ("heading", t.heading), ("warn", t.warn), ("bad", t.bad)] {
                        check(what, c, &g, TEXT);
                    }
                    for (what, c) in [("text", t.text), ("item", t.item), ("strong", t.strong), ("dim_on", t.dim_on), ("faint_on", t.faint_on)] {
                        check(what, c, &[t.selected, t.tab, t.hover, t.picked, t.key, t.pill], TEXT);
                    }
                    check("item", t.item, &[t.hover, t.picked, t.key, t.pill], TEXT);
                    check("dim", t.dim, &[t.thumb, t.preview], TEXT);
                    check("on_accent", t.on_accent, &[t.accent], TEXT);
                    check("focus", t.focus, &[&g[..], &[t.selected]].concat(), SIGN);
                    check("accent", t.accent, &[t.pane, t.band, t.raised], if gradient { 1.5 } else { 2.0 });
                    check("help", t.help, &t.help_grounds(), TEXT);
                    // The smallest text is never darker than agreed.
                    assert!(parts(t.faint).iter().all(|v| *v >= 168.0));
                }
            }
        }
        // Those that the user makes can be anything. Text is read on all of them.
        for accent in [0, 0xffffff, 0xff0000, 0xffff00, 0x0000ff, 0x808080, 0x2d2d2d] {
            for gradient in [false, true] {
                let t = Theme::of(&Look { accent, gradient, ..Default::default() }, &[]);
                assert!(contrast(t.on_accent, t.accent) >= TEXT && [t.text, t.item, t.strong, t.dim_on, t.faint_on].iter().all(|c| contrast(*c, t.selected) >= TEXT), "{accent:06x} {gradient}");
                assert!(t.grounds().iter().all(|g| contrast(t.focus, *g) >= SIGN), "{accent:06x} {gradient}");
            }
        }
        eprintln!("{n} pairs, worst text {:.2}: {}", worst.0, worst.1);
    }

    #[test]
    fn the_first_look_is_the_one_that_was_there() {
        let (a, b) = (Theme::standard(&[]), Theme::of(&Look::default(), &[]));
        assert_eq!((a.window, a.pane, a.raised, a.selected, a.focus, a.accent, a.list_row, a.side_row, a.r_pane), (b.window, b.pane, b.raised, b.selected, b.focus, b.accent, b.list_row, b.side_row, b.r_pane));
        // Greys keep how bright they are.
        assert_eq!((hsl(220.0, 0.0, 45.0 / 255.0), mix(0x5f7ea3, 0, 0.0)), (0x2d2d2d, 0x5f7ea3));
        assert_eq!(hsl(225.0, 0.24, 0.5), 0x61709e);
        let odd = Theme::of(&Look { tint: "?".into(), corners: "?".into(), density: "?".into(), font: "?".into(), ..Default::default() }, &[]);
        assert_eq!((odd.pane, odd.r_pane, odd.side_row), (b.pane, b.r_pane, b.side_row));
        assert_eq!(Theme::of(&Look { font: "biz".into(), ..Default::default() }, &["BIZ UDPゴシック".into()]).font.family, "BIZ UDPゴシック");
    }
}
