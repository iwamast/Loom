//! The panel that gives a folder its colour and its picture, or the app its accent.
//!
//! What is moved is seen at once where it belongs, but nothing is written before the choice is made.
use super::frame::{text, tip};
use super::places::{COLORS, shades};
use super::setup::{plain, strong, way};
use super::*;
use crate::settings::ACCENT;
use crate::shellicon::Of;
use crate::theme::{self, ACCENTS, contrast};
use std::path::Path;
use std::sync::{Arc, OnceLock};

const WIDTH: f32 = 274.0;
const AREA_H: f32 = 140.0;
/// Pictures in a row, and how high a row is.
const IN_ROW: usize = 5;
const CELL_H: f32 = 46.0;
/// Pictures of the user are kept no larger than this.
const LARGEST: u32 = 256;

/// Signs of the font that Windows has for its own, to be laid over a folder.
const SIGNS: [(u32, &str); 44] = [
    (0xe80f, "ホーム"), (0xe735, "星"), (0xeb52, "ハート"), (0xe7c1, "旗"), (0xe718, "ピン"), (0xe8ec, "タグ"), (0xe72e, "鍵"), (0xe8c9, "重要"), (0xe73e, "チェック"),
    (0xe7b8, "パッケージ"), (0xe81e, "レイヤー"), (0xe8b9, "画像"), (0xe7aa, "写真"), (0xe722, "カメラ"), (0xe714, "ビデオ"), (0xe8b2, "ムービー"), (0xe768, "再生"), (0xe8d6, "音楽"), (0xe790, "パレット"), (0xe771, "ブラシ"),
    (0xe706, "明るさ"), (0xe793, "ライト"), (0xe753, "雲"), (0xe945, "稲妻"), (0xeb42, "しずく"), (0xe8be, "葉"), (0xe774, "地球"), (0xe707, "場所"), (0xe77b, "人"), (0xe716, "人々"),
    (0xe7fc, "ゲーム"), (0xea86, "パズル"), (0xe943, "コード"), (0xe756, "コマンド"), (0xe90f, "工具"), (0xe713, "歯車"), (0xe8a5, "文書"), (0xe8f1, "ライブラリ"), (0xe7be, "学習"), (0xe71b, "リンク"),
    (0xe896, "ダウンロード"), (0xe898, "アップロード"), (0xe81c, "履歴"), (0xe821, "仕事"),
];

#[derive(Clone, PartialEq, Debug)]
pub(super) enum For {
    Folders(Vec<String>),
    Accent,
}

#[derive(Clone, Copy, PartialEq, Debug)]
pub(super) enum Page {
    Color,
    Signs,
    /// The icons that come with Windows.
    Windows,
    /// Those of the programs that are installed.
    Programs,
    /// What the user has put into the folder for it.
    Mine,
    /// Those in a program that the user chose.
    Inside,
}

pub(super) struct Picker {
    what: For,
    at: Point<Pixels>,
    pub page: Page,
    root: FocusHandle,
    /// The area of shades and the strip of hues.
    ways: [FocusHandle; 2],
    places: [Rc<Cell<Bounds<Pixels>>>; 2],
    /// The one that the mouse holds.
    grab: Option<usize>,
    /// Hexadecimal, then red, green and blue.
    pub inputs: [Entity<input::TextInput>; 4],
    /// 0 to 360, and 0 to 1 twice. Kept beside the colour: a grey has no hue of its own.
    hsv: [f32; 3],
    pub rgb: u32,
    /// The colour, and the icon, were chosen here. Else each folder keeps its own.
    dyed: bool,
    signed: bool,
    /// The icon that is chosen, as folders remember them, or as `icons_in` names them.
    pub icon: Option<String>,
    stock: Vec<String>,
    inside: Vec<String>,
    /// Without a value while they are looked for.
    /// With their names.
    programs: Option<Vec<(String, String)>>,
    mine: Vec<String>,
}

fn rgb_of([h, s, v]: [f32; 3]) -> u32 {
    [5.0, 3.0, 1.0].into_iter().fold(0, |c, n| {
        let k = (n + h / 60.0) % 6.0;
        c << 8 | ((v - v * s * k.min(4.0 - k).clamp(0.0, 1.0)) * 255.0).round() as u32
    })
}

/// `hue` is for colours that have none.
fn hsv_of(c: u32, hue: f32) -> [f32; 3] {
    let [r, g, b] = [16, 8, 0].map(|i| ((c >> i) & 0xff) as f32 / 255.0);
    let (v, d) = (r.max(g).max(b), r.max(g).max(b) - r.min(g).min(b));
    if d == 0.0 {
        return [hue, 0.0, v];
    }
    let h = if v == r { (g - b) / d } else if v == g { (b - r) / d + 2.0 } else { (r - g) / d + 4.0 };
    [(h * 60.0).rem_euclid(360.0), d / v, v]
}

fn hex(c: u32) -> String {
    format!("#{c:06x}")
}

/// Letters and digits of an input method count, too.
fn narrow(t: &str) -> String {
    t.trim().chars().map(|c| if ('！'..='～').contains(&c) { char::from_u32(c as u32 - 0xfee0).unwrap() } else { c }).collect()
}

fn from_hex(t: &str) -> Option<u32> {
    let t = narrow(t);
    let t = t.strip_prefix('#').unwrap_or(&t);
    (t.len() == 6 && t.bytes().all(|b| b.is_ascii_hexdigit())).then(|| u32::from_str_radix(t, 16).unwrap())
}

/// The sign that is laid over a folder.
pub(super) fn sign_of(icon: &str) -> Option<char> {
    icon.strip_prefix("glyph:").and_then(|x| u32::from_str_radix(x, 16).ok()).and_then(char::from_u32)
}

/// What takes the place of the folder's own picture. `icons`: where those of the user are.
pub(super) fn source_of(icon: &str, icons: &Path) -> Option<Of> {
    if let Some(name) = icon.strip_prefix("image:") {
        return (!name.contains(['/', '\\', ':'])).then(|| Of::Image(icons.join(name)));
    }
    if let Some((file, n)) = icon.strip_prefix("file:").and_then(|i| i.rsplit_once(',')) {
        return Some(Of::Inside(file.into(), n.parse().ok()?));
    }
    if let Some(file) = icon.strip_prefix("app:") {
        return Some(Of::File(file.into(), 0));
    }
    if let Some(file) = icon.strip_prefix("mine:") {
        return Some(Of::Image(file.into()));
    }
    let (dll, n) = icon.strip_prefix("dll:")?.rsplit_once(',')?;
    Some(Of::Stock(shellicon::STOCK.into_iter().find(|s| *s == dll)?, n.parse().ok()?))
}

/// Makes a small copy of a picture, which stays when the picture itself is moved or deleted. The text that names it.
fn take_image(from: &Path, icons: &Path) -> anyhow::Result<String> {
    let small = shellicon::picture(from, LARGEST)?;
    let small = if small.width().max(small.height()) > LARGEST { small.resize(LARGEST, LARGEST, image::imageops::FilterType::Lanczos3) } else { small };
    keep_image(&small.to_rgba8(), icons)
}

/// The name of an icon in a program is good for showing it. What is kept is a picture, as programs come and go.
fn take_icon(icon: &str, icons: &Path) -> anyhow::Result<String> {
    let made = match source_of(icon, icons) {
        Some(Of::Inside(file, i)) => shellicon::take_from(&file, i),
        Some(Of::File(file, _)) => shellicon::shown_for(&file),
        Some(Of::Image(file)) => return take_image(&file, icons),
        _ => None,
    };
    keep_image(&made.ok_or_else(|| anyhow::anyhow!("アイコンを取り出せません"))?, icons)
}

fn keep_image(i: &image::RgbaImage, icons: &Path) -> anyhow::Result<String> {
    use std::hash::{DefaultHasher, Hash, Hasher};
    let mut h = DefaultHasher::new();
    (i.dimensions(), i.as_raw()).hash(&mut h);
    let name = format!("{:016x}.png", h.finish());
    std::fs::create_dir_all(icons)?;
    i.save(icons.join(&name))?;
    Ok(format!("image:{name}"))
}

/// Those to choose from. The only one is taken at once.
fn icons_in(file: &Path, icons: &Path) -> anyhow::Result<Vec<String>> {
    let v: Vec<_> = (0..shellicon::count_in(file)).map(|i| format!("file:{},{i}", file.display())).collect();
    anyhow::ensure!(!v.is_empty(), "このファイルにはアイコンが入っていません");
    if v.len() == 1 { Ok(vec![take_icon(&v[0], icons)?]) } else { Ok(v) }
}

/// Pictures in here are offered as icons, in all projects.
pub(super) fn my_folder() -> Option<PathBuf> {
    loom_catalog::data_roots().ok().map(|d| d.0.join("icons"))
}

fn my_icons() -> Vec<String> {
    let files = my_folder().and_then(|d| std::fs::read_dir(d).ok()).into_iter().flatten().flatten().map(|e| e.path());
    let mut v: Vec<_> = files.filter(|p| p.extension().is_some_and(|e| shellicon::PICTURES.iter().any(|x| e.eq_ignore_ascii_case(x)))).map(|p| format!("mine:{}", p.display())).collect();
    v.sort_by_key(|n| n.to_lowercase());
    v
}

/// All hues around, white in the middle.
fn wheel() -> Arc<RenderImage> {
    static WHEEL: OnceLock<Arc<RenderImage>> = OnceLock::new();
    WHEEL.get_or_init(|| {
        let n = 96;
        let i = image::RgbaImage::from_fn(n, n, |x, y| {
            let half = n as f32 / 2.0;
            let (x, y) = (x as f32 + 0.5 - half, y as f32 + 0.5 - half);
            let r = (x * x + y * y).sqrt();
            let c = rgb_of([(y.atan2(x).to_degrees() + 90.0).rem_euclid(360.0), (r / half).min(1.0), 0.95]);
            // Blue first, as GPUI wants it.
            image::Rgba([c as u8, (c >> 8) as u8, (c >> 16) as u8, ((half - r).clamp(0.0, 1.0) * 255.0) as u8])
        });
        Arc::new(RenderImage::new(smallvec::smallvec![image::Frame::new(i)]))
    }).clone()
}

impl Main {
    fn icons_dir(&self) -> Option<PathBuf> {
        self.open.as_ref().map(|o| o.project.pref_dir.join("icons"))
    }

    /// The colour that a folder is being shown with while one is chosen for it.
    pub(super) fn tried(&self, dir: &str) -> Option<u32> {
        self.tried_on(dir).filter(|p| p.dyed).map(|p| p.rgb)
    }

    fn tried_on(&self, dir: &str) -> Option<&Picker> {
        self.picker.as_ref().filter(|p| matches!(&p.what, For::Folders(v) if v.iter().any(|d| d == dir)))
    }

    /// The icon that a folder is shown with, which may be one that is being chosen.
    pub(super) fn icon_of_folder(&self, dir: &str) -> Option<String> {
        match self.tried_on(dir).filter(|p| p.signed) {
            Some(p) => p.icon.clone(),
            None => self.folders.icon(dir).map(str::to_string),
        }
    }

    /// A folder beside its name, `size` wide at 100 %.
    pub(super) fn folder_sign(&self, dir: &str, size: f32) -> AnyElement {
        let color = self.tint(dir);
        let plain = || icon("folder", size, color).into_any_element();
        let Some(i) = self.icon_of_folder(dir) else { return plain() };
        let room = || div().size(s(size)).flex_none();
        if let Some(c) = sign_of(&i) {
            let Some(font) = theme::symbols() else { return plain() };
            // On a folder this small it could not be told from others: it stands for the folder.
            return room().flex().items_center().justify_center().font_family(font).font_weight(FontWeight::NORMAL).text_size(s(size)).line_height(relative(1.0)).text_color(rgb(theme::line(color))).child(c.to_string()).into_any_element();
        }
        let Some(of) = self.icons_dir().and_then(|d| source_of(&i, &d)) else { return plain() };
        // One pixel more than there is room for does no harm, and 16 is the smallest that is drawn well.
        let n = shellicon::fitting(f32::from(s(size + 1.0)) * self.dots);
        match self.shell.get(of, n) {
            Some(Some(i)) => room().child(pane::sharp(i, n)).into_any_element(),
            Some(None) => plain(),
            None => room().into_any_element(),
        }
    }

    /// A folder `w` pixels wide.
    pub(super) fn folder_art(&self, color: Option<u32>, icon: Option<&str>, w: f32, scale: f32) -> Div {
        let colors = color.map_or(th().folder, shades);
        let plain = pane::folder(w, colors);
        let Some(icon) = icon else { return plain };
        if let Some(c) = sign_of(icon) {
            let Some(font) = theme::symbols() else { return plain };
            let ink = if contrast(0xffffff, colors[0]) < 3.0 { rgba(0x00000099) } else { rgba(0xffffffd9) };
            return plain.child(div().absolute().top(px(w * 0.18)).left_0().w_full().h(px(w * 0.54)).flex().items_center().justify_center()
                .font_family(font).font_weight(FontWeight::NORMAL).text_size(px(w * 0.34)).line_height(relative(1.0)).text_color(ink).child(c.to_string()));
        }
        let Some(of) = self.icons_dir().and_then(|d| source_of(icon, &d)) else { return plain };
        let n = shellicon::fitting(w * scale);
        match self.shell.get(of, n) {
            // At the bottom, as the folder itself: its name follows right below.
            Some(Some(i)) => div().size(px(w)).flex().flex_col().justify_end().child(div().w_full().h(px(n as f32 / scale)).child(pane::sharp(i, n))),
            Some(None) => plain,
            None => div().size(px(w)),
        }
    }

    // ---- choosing ----

    pub(super) fn open_picker(&mut self, what: For, at: Point<Pixels>, window: &mut Window, cx: &mut Context<Self>) {
        let (start, icon) = match &what {
            For::Accent => (self.set.look.accent, None),
            For::Folders(v) => match v.first() {
                Some(d) => (self.tint(d), self.folders.icon(d).map(str::to_string)),
                None => return,
            },
        };
        let way = |i, cx: &mut Context<Self>| cx.focus_handle().tab_index(i).tab_stop(true);
        let inputs = [0; 4].map(|_| {
            let i = cx.new(input::TextInput::new);
            i.update(cx, |i, _| i.focus = i.focus.clone().tab_index(0).tab_stop(true));
            // Only what the user types: the others follow.
            cx.subscribe_in(&i, window, |m, i, _: &input::Changed, w, cx| if i.read(cx).focus.is_focused(w) { m.typed_color(w, cx) }).detach();
            i
        });
        let p = Picker { what, at, page: Page::Color, root: cx.focus_handle(), ways: [way(0, cx), way(0, cx)], places: Default::default(), grab: None, inputs, hsv: hsv_of(start, 0.0), rgb: start, dyed: false, signed: false, icon, stock: vec![], inside: vec![], programs: None, mine: vec![] };
        window.focus(&p.ways[0], cx);
        self.picker = Some(p);
        self.fill_picker(window, cx);
        cx.notify();
    }

    /// Writes the colour into all boxes but the one that is being typed in.
    fn fill_picker(&mut self, window: &Window, cx: &mut Context<Self>) {
        let Some(p) = &self.picker else { return };
        let c = p.rgb;
        let texts = [hex(c), (c >> 16).to_string(), ((c >> 8) & 0xff).to_string(), (c & 0xff).to_string()];
        for (i, t) in p.inputs.iter().zip(texts) {
            if !i.read(cx).focus.is_focused(window) {
                i.update(cx, |i, cx| i.set_text(&t, cx));
            }
        }
    }

    fn typed_color(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(p) = &self.picker else { return };
        let c = if p.inputs[0].read(cx).focus.is_focused(window) {
            from_hex(p.inputs[0].read(cx).text())
        } else {
            p.inputs[1..].iter().try_fold(0, |c, i| narrow(i.read(cx).text()).parse::<u32>().ok().map(|v| c << 8 | v.min(255)))
        };
        if let Some(c) = c {
            let hsv = hsv_of(c, p.hsv[0]);
            self.try_color(c, hsv, window, cx);
        }
    }

    fn try_color(&mut self, c: u32, hsv: [f32; 3], window: &mut Window, cx: &mut Context<Self>) {
        let Some(p) = &mut self.picker else { return };
        let new = p.rgb != c;
        (p.rgb, p.hsv, p.dyed) = (c, hsv, true);
        if new && p.what == For::Accent {
            theme::apply(&crate::settings::Look { accent: c, ..self.set.look.clone() });
            window.refresh();
        }
        self.fill_picker(window, cx);
        cx.notify();
    }

    fn shift_color(&mut self, hsv: [f32; 3], window: &mut Window, cx: &mut Context<Self>) {
        let hsv = [hsv[0].clamp(0.0, 360.0), hsv[1].clamp(0.0, 1.0), hsv[2].clamp(0.0, 1.0)];
        self.try_color(rgb_of(hsv), hsv, window, cx);
    }

    fn grab_color(&mut self, i: usize, e: &MouseDownEvent, window: &mut Window, cx: &mut Context<Self>) {
        cx.stop_propagation();
        // Or the root takes the keyboard.
        window.prevent_default();
        if let Some(p) = &mut self.picker {
            p.grab = Some(i);
            window.focus(&p.ways[i], cx);
        }
        self.picker_to(e.position, window, cx);
    }

    fn picker_to(&mut self, at: Point<Pixels>, window: &mut Window, cx: &mut Context<Self>) {
        let Some((p, g)) = self.picker.as_ref().and_then(|p| Some((p, p.grab?))) else { return };
        let b = p.places[g].get();
        let x = ((at.x - b.left()) / b.size.width.max(px(1.0))).clamp(0.0, 1.0);
        let y = ((at.y - b.top()) / b.size.height.max(px(1.0))).clamp(0.0, 1.0);
        let hsv = if g == 0 { [p.hsv[0], x, 1.0 - y] } else { [x * 360.0, p.hsv[1], p.hsv[2]] };
        self.shift_color(hsv, window, cx);
    }

    /// One of those offered. It is shown at once, but the panel stays until all is saved.
    pub(super) fn choose_color(&mut self, c: u32, window: &mut Window, cx: &mut Context<Self>) {
        let Some(hue) = self.picker.as_ref().map(|p| p.hsv[0]) else { return };
        // Or a box that has the keyboard would keep its old text.
        if let Some(p) = self.picker.as_ref().filter(|p| p.inputs.iter().any(|i| i.read(cx).focus.is_focused(window))) {
            window.focus(&p.root, cx);
        }
        self.try_color(c, hsv_of(c, hue), window, cx);
    }

    pub(super) fn choose_icon(&mut self, icon: Option<String>, cx: &mut Context<Self>) {
        if let Some(p) = &mut self.picker {
            (p.icon, p.signed) = (icon, true);
        }
        cx.notify();
    }

    /// Writes what was chosen, and closes the panel.
    pub(super) fn save_picker(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(p) = &self.picker else { return };
        let taken = match p.icon.as_deref().filter(|i| p.signed && ["file:", "app:", "mine:"].iter().any(|k| i.starts_with(k))).zip(self.icons_dir()).map(|(i, d)| take_icon(i, &d)).transpose() {
            Ok(t) => t,
            Err(e) => {
                self.error = Some(format!("アイコンにできません: {e:#}"));
                return cx.notify();
            }
        };
        let p = self.picker.take().unwrap();
        window.focus(&self.focus, cx);
        cx.notify();
        let accent = p.what == For::Accent;
        let offered = if accent { ACCENTS.iter().any(|a| a.0 == p.rgb) } else { p.rgb == th().folder[0] || COLORS.iter().any(|a| a.1 == p.rgb) };
        if p.dyed && !offered {
            self.set.use_color(p.rgb);
            self.save_set(cx);
        }
        match p.what {
            For::Accent if p.dyed => self.restyle(|l| l.accent = p.rgb, window, cx),
            For::Accent => {}
            For::Folders(dirs) => {
                if p.dyed {
                    self.paint(&dirs, Some(p.rgb).filter(|c| *c != th().folder[0]), cx);
                }
                if p.signed {
                    let r = self.folders.edit(|f| f.set_icon(&dirs, taken.as_deref().or(p.icon.as_deref())));
                    self.kept(r, cx);
                }
            }
        }
    }

    pub(super) fn close_picker(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(p) = self.picker.take() else { return };
        window.focus(&self.focus, cx);
        if p.what == For::Accent {
            self.look_changed(window, cx);
        }
        cx.notify();
    }

    fn pick_image(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let (Some(icons), Some(what)) = (self.icons_dir(), self.picker.as_ref().map(|p| p.what.clone())) else { return };
        let hwnd = self.hwnd;
        let job = cx.background_executor().spawn(async move {
            let f = win::pick_files(hwnd, "フォルダのアイコンにする画像やアプリを選ぶ", Some(("画像・アプリ・dll", "*.png;*.ico;*.svg;*.jpg;*.jpeg;*.exe;*.dll;*.icl"))).into_iter().next()?;
            let program = f.extension().is_some_and(|e| ["exe", "dll", "icl"].iter().any(|x| e.eq_ignore_ascii_case(x)));
            Some(if program { icons_in(&f, &icons) } else { take_image(&f, &icons).map(|i| vec![i]) })
        });
        cx.spawn_in(window, async move |this, cx| {
            let Some(r) = job.await else { return };
            let _ = this.update_in(cx, |m, _, cx| match r {
                // A large one takes a while. The panel may be gone by now, or be there for another folder.
                Ok(_) if m.picker.as_ref().is_none_or(|p| p.what != what) => {}
                Ok(mut v) if v.len() == 1 => m.choose_icon(v.pop(), cx),
                Ok(v) => {
                    if let Some(p) = &mut m.picker {
                        (p.page, p.inside) = (Page::Inside, v);
                    }
                    cx.notify();
                }
                Err(e) => {
                    m.error = Some(format!("アイコンにできません: {e:#}"));
                    cx.notify();
                }
            });
        })
        .detach();
    }

    pub(super) fn picker_key(&mut self, e: &KeyDownEvent, window: &mut Window, cx: &mut Context<Self>) {
        let Some(p) = &self.picker else { return };
        if p.inputs.iter().any(|i| i.read(cx).composing()) {
            return;
        }
        let way = p.ways.iter().position(|w| w.is_focused(window));
        let typing = p.inputs.iter().any(|i| i.read(cx).focus.is_focused(window));
        let [h, s, v] = p.hsv;
        let key = e.keystroke.key.as_str();
        match (key, way) {
            ("escape", _) => self.close_picker(window, cx),
            ("tab", _) => {
                // What lies behind can be reached with this key, too, but not now.
                let root = p.root.clone();
                for _ in 0..500 {
                    if e.keystroke.modifiers.shift { window.focus_prev(cx) } else { window.focus_next(cx) }
                    if root.contains_focused(window, cx) {
                        break;
                    }
                }
            }
            // Held down, it may still be the one that chose from the menu. Buttons take it for themselves.
            ("enter", _) if !e.is_held && (way.is_some() || typing || p.root.is_focused(window)) => self.save_picker(window, cx),
            ("left", Some(0)) => self.shift_color([h, s - 0.01, v], window, cx),
            ("right", Some(0)) => self.shift_color([h, s + 0.01, v], window, cx),
            ("up", Some(0)) => self.shift_color([h, s, v + 0.01], window, cx),
            ("down", Some(0)) => self.shift_color([h, s, v - 0.01], window, cx),
            ("left" | "down", Some(1)) => self.shift_color([h - 1.0, s, v], window, cx),
            ("right" | "up", Some(1)) => self.shift_color([h + 1.0, s, v], window, cx),
            _ => return,
        }
        cx.stop_propagation();
        cx.notify();
    }

    pub(super) fn turn_picker(&mut self, page: Page, cx: &mut Context<Self>) {
        let Some(p) = &mut self.picker else { return };
        p.page = page;
        if page == Page::Windows && p.stock.is_empty() {
            p.stock = shellicon::stock();
        }
        if page == Page::Mine {
            p.mine = my_icons();
        }
        if page == Page::Programs && p.programs.is_none() {
            let job = cx.background_executor().spawn(async { crate::software::installed().into_iter().map(|(n, p)| (format!("app:{}", p.display()), n)).collect::<Vec<_>>() });
            cx.spawn(async move |this, cx| {
                let v = job.await;
                let _ = this.update(cx, |m, cx| {
                    if let Some(p) = &mut m.picker {
                        p.programs = Some(v);
                    }
                    cx.notify();
                });
            })
            .detach();
        }
        cx.notify();
    }

    /// The user comes back from the folder, perhaps with more in it.
    pub(super) fn icons_again(&mut self, cx: &mut Context<Self>) {
        if self.picker.as_ref().is_some_and(|p| p.page == Page::Mine) {
            self.turn_picker(Page::Mine, cx);
        }
    }

    fn open_icon_folder(&mut self, cx: &mut Context<Self>) {
        let Some(d) = my_folder() else { return };
        if let Err(e) = std::fs::create_dir_all(&d) {
            self.error = Some(format!("フォルダを作れません: {e}"));
            return cx.notify();
        }
        #[cfg(not(test))]
        crate::launch::launch(d, crate::launch::How::Default, self.hwnd, |_| {});
    }

    // ---- drawing ----

    /// The round button that opens the panel for the accent.
    pub(super) fn accent_button(&self, cx: &mut Context<Self>) -> Stateful<Div> {
        let c = self.set.look.accent;
        let own = !ACCENTS.iter().any(|a| a.0 == c);
        way(div().id("accent-own").size(s(34.0)).rounded(s(17.0)).border_2().border_color(if own { rgb(th().strong) } else { rgba(0) }).flex().items_center().justify_center().cursor_pointer()
            .child(div().relative().size(s(26.0)).flex().items_center().justify_center().child(img(wheel()).absolute().size_full())
                .when(own, |d| d.child(div().relative().size(s(18.0)).rounded(s(9.0)).bg(rgb(c)).flex().items_center().justify_center().text_color(rgb(th().on_accent)).child("✓")))))
            .tooltip(tip("自由な色を選ぶ"))
            .on_click(cx.listener(|m, e: &ClickEvent, w, cx| m.open_picker(For::Accent, e.position(), w, cx)))
    }

    pub(super) fn picker_panel(&mut self, window: &mut Window, cx: &mut Context<Self>) -> Option<AnyElement> {
        if !self.dialogs.is_empty() {
            return None;
        }
        let p = self.picker.take()?;
        let t = th();
        let accent = p.what == For::Accent;
        let (sample, name) = match &p.what {
            For::Accent => (div().size(s(26.0)).rounded(s(13.0)).bg(rgb(p.rgb)), "アクセントの色".to_string()),
            For::Folders(v) => {
                let art = self.folder_art(Some(p.rgb), p.icon.as_deref(), f32::from(s(38.0)), window.scale_factor());
                (art, if v.len() == 1 { self.place_name(&v[0]) } else { format!("{} 個のフォルダ", v.len()) })
            }
        };
        let head = div().h(s(38.0)).flex().items_center().gap(s(10.0)).child(sample.flex_none()).child(text(name).flex_1().min_w_0().text_size(s(t.size)).font_weight(FontWeight::SEMIBOLD).text_color(rgb(t.strong)));
        let part = |id: &'static str, name: &'static str, on: bool, page: Page, cx: &mut Context<Self>| {
            way(div().id(id).flex_1().h_full().flex().items_center().justify_center().rounded(s(t.r_button)).border_1().border_color(rgba(0)).cursor_pointer().text_size(s(t.size_list)).text_color(rgb(if on { t.strong } else { t.dim }))
                .when(on, |d| d.bg(rgb(t.picked))).when(!on, |d| d.hover(|x| x.bg(rgb(t.hover)))).child(name))
                .on_click(cx.listener(move |m, _, _, cx| m.turn_picker(page, cx)))
        };
        let parts = (!accent).then(|| {
            div().h(s(28.0)).p(s(2.0)).flex().gap(s(2.0)).rounded(s(t.r_band)).bg(rgb(t.field))
                .child(part("pick-color", "色", p.page == Page::Color, Page::Color, cx))
                .child(part("pick-icon", "アイコン", p.page != Page::Color, Page::Signs, cx))
        });
        let footer = div().pt(s(4.0)).flex().gap(s(6.0))
            .child(plain("picker-reset", "既定に戻す").on_click(cx.listener(|m, _, w, cx| match m.picker.as_ref().map(|p| (&p.what, p.page)) {
                Some((For::Accent, _)) => m.choose_color(ACCENT, w, cx),
                Some((_, Page::Color)) => m.choose_color(th().folder[0], w, cx),
                _ => m.choose_icon(None, cx),
            })))
            .child(div().flex_1())
            .child(plain("picker-cancel", "キャンセル").on_click(cx.listener(|m, _, w, cx| m.close_picker(w, cx))))
            .child(strong("picker-ok", "保存").on_click(cx.listener(|m, _, w, cx| m.save_picker(w, cx))));
        let body = if p.page == Page::Color { self.picker_colors(&p, window, cx) } else { self.picker_icons(&p, cx) };
        let me = cx.entity();
        // Wherever the mouse goes while it holds something here.
        let follow = canvas(|_, _, _| {}, move |_, _, w, _| {
            let other = me.clone();
            w.on_mouse_event(move |e: &MouseMoveEvent, phase, w, cx| {
                if phase == DispatchPhase::Capture {
                    me.update(cx, |m, cx| {
                        if e.pressed_button == Some(MouseButton::Left) { m.picker_to(e.position, w, cx) } else if let Some(p) = &mut m.picker { p.grab = None }
                    });
                }
            });
            w.on_mouse_event(move |_: &MouseUpEvent, phase, _, cx| {
                if phase == DispatchPhase::Capture {
                    other.update(cx, |m, _| if let Some(p) = &mut m.picker { p.grab = None });
                }
            });
        }).absolute().size_0();
        let panel = div().id("picker").occlude().track_focus(&p.root).w(s(WIDTH)).max_h(window.viewport_size().height - px(12.0)).overflow_y_scroll().p(s(12.0)).flex().flex_col().gap(s(8.0)).rounded(s(8.0)).bg(rgb(t.popup)).border_1().border_color(rgb(t.popup_edge)).shadow_lg()
            .on_mouse_down_out(cx.listener(|m, _, w, cx| if m.picker.as_ref().is_some_and(|p| !p.dyed && !p.signed) { m.close_picker(w, cx) }))
            .child(head.flex_none()).children(parts.map(|x| x.flex_none())).child(body.flex_none()).child(footer.flex_none()).child(follow);
        // A choice is not lost by a click beside the panel, nor does the click do anything there. The wheel still scrolls.
        let guard = (p.dyed || p.signed).then(|| deferred(div().id("picker-guard").absolute().top(s(super::frame::TITLE_H)).left_0().right_0().bottom_0().block_mouse_except_scroll()).with_priority(1));
        let at = p.at;
        self.picker = Some(p);
        let panel = deferred(anchored().position(at).snap_to_window_with_margin(px(6.0)).child(panel)).with_priority(2);
        Some(div().absolute().inset_0().children(guard).child(panel).into_any_element())
    }

    fn picker_colors(&self, p: &Picker, window: &Window, cx: &mut Context<Self>) -> Div {
        let t = th();
        let title = |x: &'static str| div().text_size(s(t.size_small)).text_color(rgb(t.dim)).child(x);
        let row = || div().flex().gap(s(5.0));
        let square = |id: (&'static str, usize), c: u32| {
            way(div().id(id).size(s(20.0)).flex_none().rounded(s(4.0)).bg(rgb(c)).cursor_pointer().border_1().border_color(rgba(0xffffff30)).when(c == p.rgb, |d| d.border_2().border_color(rgb(t.strong))))
        };
        let offers: Vec<(u32, &str)> = match p.what {
            For::Accent => ACCENTS.to_vec(),
            For::Folders(_) => [(t.folder[0], "既定")].into_iter().chain(COLORS.iter().map(|c| (c.1, c.0))).collect(),
        };
        let offers = offers.into_iter().enumerate().map(|(i, (c, name))| square(("preset", i), c).tooltip(tip(name)).on_click(cx.listener(move |m, _, w, cx| m.choose_color(c, w, cx)))).collect::<Vec<_>>();
        let used = (0..crate::settings::USED).map(|i| match self.set.used.get(i) {
            Some(&c) => square(("used", i), c).tooltip(tip(hex(c))).on_click(cx.listener(move |m, _, w, cx| m.choose_color(c, w, cx))).into_any_element(),
            None => div().size(s(20.0)).flex_none().rounded(s(4.0)).border_1().border_dashed().border_color(rgb(t.popup_edge)).into_any_element(),
        }).collect::<Vec<_>>();
        let seen = |i: usize| {
            let at = p.places[i].clone();
            canvas(move |b, _, _| at.set(b), |_, _, _, _| {}).absolute().inset_0()
        };
        let [h, sat, v] = p.hsv;
        let fade = |angle, a: Rgba, b: Rgba| linear_gradient(angle, linear_color_stop(a, 0.0), linear_color_stop(b, 1.0));
        // Around what the mouse holds: seen on every colour.
        let mark = |on: bool| div().absolute().border_2().border_color(rgb(0xffffff)).shadow(vec![BoxShadow { color: black().opacity(0.8), offset: Point::default(), blur_radius: px(1.0), spread_radius: px(if on { 2.0 } else { 1.0 }), inset: false }]);
        let on = |i: usize| p.ways[i].is_focused(window);
        let area = div().id("shades").track_focus(&p.ways[0]).relative().w_full().h(s(AREA_H)).cursor_crosshair()
            .child(div().absolute().inset_0().rounded(s(3.0)).bg(fade(90.0, rgb(0xffffff), rgb(rgb_of([h, 1.0, 1.0])))))
            .child(div().absolute().inset_0().rounded(s(3.0)).bg(fade(180.0, rgba(0), rgba(0x000000ff))))
            .child(seen(0))
            .child(mark(on(0)).size(s(12.0)).rounded(s(6.0)).left(relative(sat)).top(relative(1.0 - v)).ml(s(-6.0)).mt(s(-6.0)).bg(rgb(p.rgb)))
            .on_mouse_down(MouseButton::Left, cx.listener(|m, e, w, cx| m.grab_color(0, e, w, cx)));
        let hues = canvas(|_, _, _| {}, |b: Bounds<Pixels>, _, w, _| {
            let edge = |i: usize| b.left() + (b.size.width * (i as f32 / 6.0)).round();
            for i in 0..6 {
                let c = |i: usize| rgb(rgb_of([i as f32 * 60.0 % 360.0, 1.0, 1.0]));
                let part = Bounds::from_corners(point(edge(i), b.top()), point(edge(i + 1), b.bottom()));
                w.paint_quad(fill(part, linear_gradient(90.0, linear_color_stop(c(i), 0.0), linear_color_stop(c(i + 1), 1.0))));
            }
        }).absolute().inset_0();
        let strip = div().id("hues").track_focus(&p.ways[1]).relative().w_full().h(s(14.0)).cursor_ew_resize().child(hues).child(seen(1))
            .child(mark(on(1)).w(s(8.0)).h(s(18.0)).top(s(-2.0)).rounded(s(2.0)).left(relative(h / 360.0)).ml(s(-4.0)).bg(rgb(rgb_of([h, 1.0, 1.0]))))
            .on_mouse_down(MouseButton::Left, cx.listener(|m, e, w, cx| m.grab_color(1, e, w, cx)));
        let field = |i: usize, w: f32| {
            let on = p.inputs[i].read(cx).focus.is_focused(window);
            div().w(s(w)).flex_none().h(s(24.0)).px(s(5.0)).rounded(s(t.r_button)).bg(rgb(t.field)).border_1().border_color(rgb(if on { t.focus } else { t.raised_edge })).font(t.mono.clone()).text_size(s(t.size_small)).text_color(rgb(t.item)).child(p.inputs[i].clone())
        };
        let numbers = ["R", "G", "B"].into_iter().enumerate().map(|(i, x)| div().flex().items_center().gap(s(4.0)).child(title(x)).child(field(i + 1, 36.0))).collect::<Vec<_>>();
        div().flex().flex_col().gap(s(8.0))
            .child(title("プリセット")).child(row().children(offers))
            .child(title("最近使った色")).child(row().children(used))
            .child(area).child(strip)
            .child(div().flex().items_center().justify_between().child(field(0, 72.0)).children(numbers))
    }

    fn picker_icons(&self, p: &Picker, cx: &mut Context<Self>) -> Div {
        let t = th();
        let (id, n) = match p.page {
            Page::Windows => ("list-windows", p.stock.len()),
            Page::Inside => ("list-inside", p.inside.len()),
            Page::Programs => ("list-programs", p.programs.as_ref().map_or(0, Vec::len)),
            Page::Mine => ("list-mine", p.mine.len()),
            _ => ("list-signs", SIGNS.len() + 1),
        };
        let list = uniform_list(id, n.div_ceil(IN_ROW), cx.processor(|m, r, w, cx| m.icon_rows(r, w, cx))).size_full();
        let wide = |id: &'static str, name: &'static str| plain(id, name).flex_1().justify_center();
        let empty = match p.page {
            Page::Programs if p.programs.is_none() => Some("アプリを探しています…"),
            Page::Programs if n == 0 => Some("アプリが見つかりません"),
            Page::Mine if n == 0 => Some("フォルダに入れた画像がここに並びます"),
            _ => None,
        };
        let part = |id: &'static str, name: &'static str, hint: &'static str, page: Page, cx: &mut Context<Self>| {
            let on = p.page == page;
            way(div().id(id).flex_1().h(s(24.0)).flex().items_center().justify_center().rounded(s(t.r_button)).border_1().border_color(rgba(0)).cursor_pointer().text_size(s(t.size_small)).text_color(rgb(if on { t.strong } else { t.dim }))
                .when(on, |d| d.bg(rgb(t.picked))).when(!on, |d| d.hover(|x| x.bg(rgb(t.hover)))).child(name))
                .tooltip(tip(hint)).on_click(cx.listener(move |m, _, _, cx| m.turn_picker(page, cx)))
        };
        div().flex().flex_col().gap(s(8.0))
            .child(div().flex().gap(s(2.0))
                .child(part("icon-signs", "線", "フォルダに重ねる線のアイコン", Page::Signs, cx))
                .child(part("icon-programs", "アプリ", "このPCに入っているアプリのアイコン", Page::Programs, cx))
                .child(part("icon-windows", "Windows", "Windows に入っているアイコン", Page::Windows, cx))
                .child(part("icon-mine", "マイ画像", "自分の画像（png・ico・svg・jpg）。どのプロジェクトでも使えます", Page::Mine, cx)))
            .child(div().relative().h(s(CELL_H * 6.0)).child(list).children(empty.map(|x| div().absolute().inset_0().flex().items_center().justify_center().text_size(s(t.size_small)).text_color(rgb(t.dim)).child(x))))
            .child(div().flex().gap(s(6.0))
                .child(wide("icon-image", "画像・exe…").on_click(cx.listener(|m, _, w, cx| m.pick_image(w, cx))))
                .when(p.page == Page::Mine, |d| d.child(wide("icon-folder", "フォルダを開く").on_click(cx.listener(|m, _, _, cx| m.open_icon_folder(cx))))))
    }

    fn icon_rows(&mut self, rows: Range<usize>, window: &mut Window, cx: &mut Context<Self>) -> Vec<Div> {
        let (t, scale) = (th(), window.scale_factor());
        let Some(p) = &self.picker else { return vec![] };
        let (color, signs, now) = (p.rgb, p.page == Page::Signs, p.icon.clone());
        let cells: Vec<(Option<String>, SharedString)> = if p.page == Page::Programs {
            p.programs.iter().flatten().skip(rows.start * IN_ROW).take(rows.len() * IN_ROW).map(|(i, n)| (Some(i.clone()), n.clone().into())).collect()
        } else if !signs {
            let all = match p.page {
                Page::Windows => &p.stock,
                Page::Mine => &p.mine,
                _ => &p.inside,
            };
            all.iter().skip(rows.start * IN_ROW).take(rows.len() * IN_ROW).map(|i| (Some(i.clone()), i.split_once(':').map_or("", |i| i.1).rsplit(['\\', '/']).next().unwrap_or("").to_string().into())).collect()
        } else {
            [(None, "アイコンなし".into())].into_iter().chain(SIGNS.iter().map(|(c, name)| (Some(format!("glyph:{c:X}")), (*name).into()))).skip(rows.start * IN_ROW).take(rows.len() * IN_ROW).collect()
        };
        let first = rows.start * IN_ROW;
        let mut cells = cells.into_iter().enumerate().map(|(i, (icon, name))| {
            let w = f32::from(s(if icon.as_ref().is_some_and(|i| sign_of(i).is_none()) { 32.0 } else { 36.0 }));
            let art = self.folder_art(Some(color), icon.as_deref(), w, scale);
            let on = icon == now;
            // There is nothing to see in some of them.
            if let Some(of) = icon.as_deref().filter(|_| !signs).and_then(|i| source_of(i, Path::new(""))) {
                if matches!(self.shell.get(of, shellicon::fitting(w * scale)), Some(None)) {
                    return div().w(relative(1.0 / IN_ROW as f32)).h(s(CELL_H - 2.0)).into_any_element();
                }
            }
            way(div().id(("icon", first + i)).w(relative(1.0 / IN_ROW as f32)).h(s(CELL_H - 2.0)).flex().items_center().justify_center().rounded(s(t.r_band)).border_1().border_color(if on { rgb(t.accent) } else { rgba(0) }).cursor_pointer().when(on, |d| d.bg(rgb(t.selected))).hover(|x| x.bg(rgb(t.hover))).child(art))
                .tooltip(tip(name)).on_click(cx.listener(move |m, _, _, cx| m.choose_icon(icon.clone(), cx))).into_any_element()
        }).collect::<Vec<_>>().into_iter();
        rows.map(|_| div().w_full().h(s(CELL_H)).flex().children(cells.by_ref().take(IN_ROW))).collect()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use core::prelude::v1::test; // not the one from the glob import of gpui

    #[test]
    fn colours_there_and_back() {
        for (c, hsv) in [(0xff0000, [0.0, 1.0, 1.0]), (0x00ff00, [120.0, 1.0, 1.0]), (0x0000ff, [240.0, 1.0, 1.0]), (0xffffff, [7.0, 0.0, 1.0]), (0, [7.0, 0.0, 0.0])] {
            assert_eq!((hsv_of(c, 7.0), rgb_of(hsv)), (hsv, c), "{c:06x}");
        }
        for c in (0..0x1000000).step_by(4099) {
            assert_eq!(rgb_of(hsv_of(c, 0.0)), c, "{c:06x}");
        }
        assert_eq!([" #2F7d6b", "2f7d6b", "＃２ｆ７ｄ６ｂ"].map(from_hex), [Some(0x2f7d6b); 3]);
        assert_eq!(["", "#2f7", "#2f7d6b0", "+f7d6b", "zzzzzz"].map(from_hex), [None; 5]);
    }

    #[test]
    fn what_icons_are_called() {
        let d = Path::new("d");
        assert_eq!((sign_of("glyph:E80F"), sign_of("dll:shell32.dll,3"), sign_of("glyph:x")), (Some('\u{e80f}'), None, None));
        assert_eq!(source_of("dll:shell32.dll,3", d), Some(Of::Stock("shell32.dll", 3)));
        assert_eq!(source_of("image:a.png", d), Some(Of::Image(d.join("a.png"))));
        assert_eq!(source_of(r"file:C:\a, b\x.exe,2", d), Some(Of::Inside(r"C:\a, b\x.exe".into(), 2)));
        assert!(["dll:C:/evil.dll,3", "dll:shell32.dll", "image:../a.png", "other"].iter().all(|i| source_of(i, d).is_none()));
    }

    #[test]
    fn pictures_are_copied() {
        let d = tempfile::tempdir().unwrap();
        let (png, line) = (d.path().join("a.png"), d.path().join("b.svg"));
        image::RgbaImage::from_pixel(600, 300, image::Rgba([200, 10, 20, 255])).save(&png).unwrap();
        std::fs::write(&line, r##"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 10 10"><rect width="10" height="10" fill="#c80a14"/></svg>"##).unwrap();
        for (f, want) in [(&png, (256, 128)), (&line, (256, 256))] {
            let name = take_image(f, &d.path().join("icons")).unwrap();
            let i = image::open(d.path().join("icons").join(name.strip_prefix("image:").unwrap())).unwrap().to_rgba8();
            assert_eq!((i.dimensions(), i.get_pixel(60, 60).0), (want, [200, 10, 20, 255]));
        }
        // Programs: a list to choose from, or the only one at once.
        let root = PathBuf::from(std::env::var_os("SystemRoot").unwrap());
        let many = icons_in(&root.join("System32").join("shell32.dll"), d.path()).unwrap();
        let kept = take_icon(&many[3], d.path()).unwrap();
        assert!(many.len() > 100 && d.path().join(kept.strip_prefix("image:").unwrap()).exists());
        // What Windows shows for a program, and a drawing of the user's own folder.
        for i in [format!("app:{}", root.join("explorer.exe").display()), format!("mine:{}", line.display())] {
            assert!(take_icon(&i, d.path()).unwrap().starts_with("image:"), "{i}");
        }
        assert!(icons_in(&png, d.path()).is_err());
        std::fs::write(&png, "no picture").unwrap();
        assert!(take_image(&png, d.path()).is_err());
    }
}
