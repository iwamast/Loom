//! The light around models: beside the picture in their window, and in the settings of the project. What is changed
//! here lasts as long as the window, until it is saved for the project.
use super::frame::{button, choice, icon_button, text};
use super::model::ModelWindow;
use super::setup::{plain, tick};
use super::*;
use crate::pictures;
use clio_catalog::{ModelLight, SHARED};
use clio_viewer::STRIP;
use std::sync::Arc;

const STOPS: Range<f32> = -4.0..4.0;
const STRIP_H: f32 = 96.0;
/// The panel is this wide, or that wide in windows narrower than the last number.
pub(super) const WIDE: f32 = 320.0;
const SLIM: f32 = 220.0;
const ROOM: f32 = 800.0;

pub(super) fn column_width(window: &Window) -> f32 {
    if f32::from(window.viewport_size().width) / th().scale < ROOM { SLIM } else { WIDE }
}

pub(super) struct Changed;

#[derive(Clone, Copy, PartialEq)]
enum Part {
    Strip,
    Turn,
    Bright,
}

pub(super) struct LightPanel {
    main: WeakEntity<Main>,
    root: PathBuf,
    /// In the window of a model, where one sees what it does.
    beside: bool,
    pub value: ModelLight,
    pub saved: ModelLight,
    /// The panorama that was found to be one.
    good: Option<PathBuf>,
    /// Counts the questions about files; only the answer to the last one matters.
    asked: u64,
    error: Option<String>,
    strip: Option<(PathBuf, Arc<RenderImage>)>,
    /// Panoramas in the project, while they are to be chosen from.
    choices: Option<Vec<String>>,
    /// What was read of files already, by their keys.
    known: HashMap<u64, bool>,
    /// What the mouse moves, where it was pressed, and how far the light was turned then.
    drag: Option<(Part, f32, f32)>,
    at: [Rc<Cell<Bounds<Pixels>>>; 3],
}

impl EventEmitter<Changed> for LightPanel {}

/// Changes too small to be seen do not count.
fn alike(a: &ModelLight, b: &ModelLight) -> bool {
    let turn = (a.turn - b.turn).rem_euclid(360.0);
    a.image == b.image && a.background == b.background && turn.min(360.0 - turn) < 0.05 && (a.brightness - b.brightness).abs() < 0.01
}

/// Decoders only speak English, and of bytes.
pub(super) fn unread(error: &str) -> String {
    if error.is_ascii() { words::BROKEN.into() } else { error.into() }
}

impl LightPanel {
    pub fn new(main: WeakEntity<Main>, root: PathBuf, saved: ModelLight, beside: bool, cx: &mut Context<Self>) -> Self {
        let mut p = Self { main, root, beside, value: saved.clone(), saved, good: None, asked: 0, error: None, strip: None, choices: None, known: HashMap::new(), drag: None, at: Default::default() };
        p.look(cx);
        p
    }

    pub fn root(&self) -> &std::path::Path {
        &self.root
    }

    fn path(&self, image: &str) -> PathBuf {
        if outside(image) || image.starts_with(['/', '\\']) { image.replace('/', "\\").into() } else { self.root.join(image.replace('/', "\\")) }
    }

    /// For the viewer.
    pub fn light(&self) -> clio_viewer::Light {
        let v = &self.value;
        clio_viewer::Light { image: self.good.clone(), turn: v.turn, ev: v.brightness, back: v.background }
    }

    fn changed(&mut self, cx: &mut Context<Self>) {
        cx.emit(Changed);
        cx.notify();
    }

    /// Whether the chosen file can be used. The one before stays until that is known.
    fn look(&mut self, cx: &mut Context<Self>) {
        self.asked += 1;
        self.error = None;
        let Some(p) = self.value.image.as_ref().map(|i| self.path(i)) else {
            self.good = None;
            return self.changed(cx);
        };
        let (ticket, root, file) = (self.asked, self.root.clone(), p.clone());
        let job = cx.background_executor().spawn(async move { pictures::lights(&file, &root) });
        cx.spawn(async move |this, cx| {
            let r = job.await;
            let _ = this.update(cx, |m, cx| if m.asked == ticket {
                m.good = r.is_ok().then_some(p);
                m.error = r.err();
                m.changed(cx);
            });
        })
        .detach();
    }

    pub(super) fn choose(&mut self, image: Option<String>, cx: &mut Context<Self>) {
        self.choices = None;
        self.value.image = image;
        self.look(cx);
        cx.notify();
    }

    /// Any file. One that is no panorama changes nothing.
    pub(super) fn take(&mut self, p: PathBuf, cx: &mut Context<Self>) {
        self.asked += 1;
        let (ticket, root) = (self.asked, self.root.clone());
        let name = pictures::inside(&p, &root).unwrap_or_else(|| p.to_string_lossy().replace('\\', "/"));
        let job = cx.background_executor().spawn(async move { pictures::lights(&p, &root) });
        cx.spawn(async move |this, cx| {
            let r = job.await;
            let _ = this.update(cx, |m, cx| if m.asked == ticket {
                match r {
                    Ok(()) => m.choose(Some(name), cx),
                    Err(e) => {
                        m.error = Some(e);
                        cx.notify();
                    }
                }
            });
        })
        .detach();
    }

    fn browse(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let rx = cx.prompt_for_paths(PathPromptOptions { files: true, directories: false, multiple: false, prompt: Some(words::BROWSE_TITLE.into()) });
        cx.spawn_in(window, async move |this, cx| {
            if let Ok(Ok(Some(p))) = rx.await {
                if let Some(p) = p.into_iter().next() {
                    let _ = this.update(cx, |m, cx| m.take(p, cx));
                }
            }
        })
        .detach();
    }

    /// Only now files are looked at, and each only once.
    fn toggle_choices(&mut self, cx: &mut Context<Self>) {
        if self.choices.take().is_some() {
            return cx.notify();
        }
        self.choices = Some(vec![]);
        let files = self.main.read_with(cx, |m, _| m.entries.values().filter(|e| e.kind == Kind::Image && pictures::may_light(&e.rel)).map(|e| (e.rel.clone(), e.key)).collect::<Vec<_>>()).unwrap_or_default();
        let (root, mut known) = (self.root.clone(), std::mem::take(&mut self.known));
        let job = cx.background_executor().spawn(async move {
            known.retain(|k, _| files.iter().any(|f| f.1 == *k));
            let list: Vec<String> = files.into_iter().filter(|(rel, key)| *known.entry(*key).or_insert_with(|| pictures::lights(&root.join(rel.replace('/', "\\")), &root).is_ok())).map(|f| f.0).collect();
            (list, known)
        });
        cx.spawn(async move |this, cx| {
            let (list, known) = job.await;
            let _ = this.update(cx, |m, cx| {
                m.known = known;
                if m.choices.is_some() {
                    m.choices = Some(list);
                }
                cx.notify();
            });
        })
        .detach();
        cx.notify();
    }

    /// From the viewer.
    pub fn turned(&mut self, deg: f32, cx: &mut Context<Self>) {
        self.value.turn = deg;
        cx.notify();
    }

    pub fn seen(&mut self, image: PathBuf, strip: &str, cx: &mut Context<Self>) {
        let hex = |b: u8| (b as char).to_digit(16).unwrap_or(0) as u8;
        let mut bytes = vec![255; (STRIP.0 * STRIP.1 * 4) as usize];
        if strip.len() != bytes.len() / 4 * 6 {
            return;
        }
        for (to, from) in bytes.chunks_exact_mut(4).zip(strip.as_bytes().chunks_exact(6)) {
            // GPUI expects BGRA.
            (0..3).for_each(|c| to[2 - c] = hex(from[c * 2]) << 4 | hex(from[c * 2 + 1]));
        }
        let img = image::RgbaImage::from_raw(STRIP.0, STRIP.1, bytes).unwrap();
        self.drop_strip(cx);
        self.strip = Some((image, Arc::new(RenderImage::new(smallvec::smallvec![image::Frame::new(img)]))));
        cx.notify();
    }

    pub fn unseen(&mut self, image: &std::path::Path, error: String, cx: &mut Context<Self>) {
        if self.good.as_deref() == Some(image) {
            log(|| format!("panorama {} failed: {error}", image.display()));
            (self.good, self.error) = (None, Some(unread(&error)));
            self.changed(cx);
        }
    }

    fn drop_strip(&mut self, cx: &mut Context<Self>) {
        if let Some((_, i)) = self.strip.take() {
            cx.drop_image(i, None);
        }
    }

    /// The project has another light now. What was changed here stays.
    pub fn told(&mut self, saved: ModelLight, cx: &mut Context<Self>) {
        let same = alike(&self.value, &self.saved);
        self.saved = saved;
        if same {
            self.revert(cx);
        }
        cx.notify();
    }

    pub(super) fn revert(&mut self, cx: &mut Context<Self>) {
        let other = self.value.image != self.saved.image;
        self.value = self.saved.clone();
        if other || self.error.is_some() {
            self.look(cx);
        }
        self.changed(cx);
    }

    pub(super) fn save(&mut self, cx: &mut Context<Self>) {
        let (v, main, me) = (ModelLight { turn: (self.value.turn * 10.0).round() / 10.0 % 360.0, ..self.value.clone() }, self.main.clone(), cx.entity().downgrade());
        // It tells all panels, this one too.
        cx.defer(move |cx| {
            let r = main.update(cx, |m, cx| m.save_light(&v, cx));
            let _ = me.update(cx, |p, cx| {
                p.error = r.ok().and_then(|r| r.err()).map(|e| listing::fill(words::NOT_SAVED, &[&format!("{e:#}")]));
                cx.notify();
            });
        });
    }

    fn slide(&mut self, x: Pixels, cx: &mut Context<Self>) {
        let Some((part, from, turn)) = self.drag else { return };
        let b = self.at[part as usize].get();
        let share = |knob: f32| ((f32::from(x - b.left()) - knob) / (f32::from(b.size.width) - 2.0 * knob).max(1.0)).clamp(0.0, 1.0);
        let knob = 5.0 * th().scale;
        match part {
            Part::Strip => self.value.turn = (turn + (f32::from(x) - from) / f32::from(b.size.width).max(1.0) * 360.0).rem_euclid(360.0),
            Part::Turn => self.value.turn = (share(knob) * 360.0).round(),
            Part::Bright => self.value.brightness = ((STOPS.start + share(knob) * (STOPS.end - STOPS.start)) * 10.0).round() / 10.0,
        }
        self.changed(cx);
    }

    /// Something to drag to the side. Goes on wherever the pointer is.
    fn grip(&self, part: Part, cx: &mut Context<Self>) -> Stateful<Div> {
        let (at, me, on) = (self.at[part as usize].clone(), cx.entity().downgrade(), self.drag.is_some_and(|d| d.0 == part));
        let follow = canvas(move |b, _, _| at.set(b), move |_, _, window, _| {
            if !on {
                return;
            }
            let m = me.clone();
            window.on_mouse_event(move |e: &MouseMoveEvent, phase, _, cx| if phase.bubble() {
                let _ = m.update(cx, |m, cx| {
                    if e.pressed_button == Some(MouseButton::Left) {
                        return m.slide(e.position.x, cx);
                    }
                    m.drag = None; // it was let go somewhere else
                    cx.notify();
                });
            });
            let m = me.clone();
            window.on_mouse_event(move |_: &MouseUpEvent, phase, _, cx| if phase.bubble() {
                let _ = m.update(cx, |m, cx| {
                    m.drag = None;
                    cx.notify();
                });
            });
        });
        let id = ["strip", "turn", "bright"][part as usize];
        div().id(id).debug_selector(|| id.into()).relative().child(follow.absolute().top_0().left_0().size_full())
            .on_mouse_down(MouseButton::Left, cx.listener(move |m, e: &MouseDownEvent, _, cx| {
                m.drag = Some((part, e.position.x.into(), m.value.turn));
                if part != Part::Strip {
                    m.slide(e.position.x, cx);
                }
                cx.notify();
            }))
    }

    fn slider(&self, part: Part, name: &'static str, share: f32, value: String, cx: &mut Context<Self>) -> Div {
        let t = th();
        // The knob stays inside: its place is a share of what is left beside it.
        let track = self.grip(part, cx).flex_1().min_w_0().h(s(24.0)).cursor_pointer()
            .child(div().absolute().top(s(11.0)).left_0().w_full().h(s(2.0)).rounded(s(1.0)).bg(rgb(t.raised_edge)))
            .child(div().absolute().top_0().left_0().w_full().h_full().pr(s(10.0)).child(div().relative().size_full().child(div().absolute().top(s(7.0)).left(relative(share.clamp(0.0, 1.0))).size(s(10.0)).rounded(s(5.0)).bg(rgb(t.accent)))));
        div().flex().items_center().gap(s(8.0)).child(div().min_w(s(44.0)).flex_none().max_w(relative(0.5)).child(name)).child(track)
            .child(div().w(s(38.0)).flex_none().flex().justify_end().text_color(rgb(t.item)).child(value))
    }

    /// The middle is what one sees behind the model from the front.
    fn wide(&self, cx: &mut Context<Self>) -> Option<Stateful<Div>> {
        let (good, t) = (self.good.as_ref()?, th());
        let shown = self.strip.as_ref().filter(|p| p.0 == *good);
        let off = (self.value.turn / 360.0).rem_euclid(1.0);
        let pic = |left: f32, i: &Arc<RenderImage>| img(i.clone()).absolute().top_0().left(relative(left)).w(relative(1.0)).h_full().object_fit(ObjectFit::Fill);
        Some(self.grip(Part::Strip, cx).w_full().h(s(STRIP_H)).rounded(s(t.r_button)).overflow_hidden().bg(rgb(t.field)).cursor_ew_resize()
            .children(shown.map(|p| pic(off - 1.0, &p.1)))
            .children(shown.map(|p| pic(off, &p.1)))
            .when(shown.is_none(), |d| d.flex().items_center().justify_center().text_size(s(t.size_small)).child(div().quiet(t.dim).child(words::IMAGE_LOADING)))
            // Dark and light, to be seen on anything.
            .child(div().absolute().top_0().left(relative(0.5)).ml(px(-1.0)).w(px(3.0)).h_full().bg(rgba(0x00000080)))
            .child(div().absolute().top_0().left(relative(0.5)).w(px(1.0)).h_full().bg(rgb(0xffffff))))
    }
}

#[cfg(test)]
impl LightPanel {
    pub fn offered(&self) -> Vec<String> {
        self.choices.clone().unwrap_or_default()
    }

    pub fn says(&self) -> Option<String> {
        self.error.clone()
    }
}

impl Render for LightPanel {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let (t, v) = (th(), self.value.clone());
        let slim = self.beside && column_width(window) < WIDE;
        let name = v.image.as_ref().map_or(words::NO_IMAGE, |i| i.rsplit('/').next().unwrap_or(i)).to_string();
        let list = self.choices.as_ref().map(|c| {
            div().id("light-list").max_h(s(200.0)).overflow_y_scroll().py(s(2.0)).rounded(s(t.r_button)).bg(rgb(t.raised)).border_1().border_color(rgb(t.raised_edge))
                .child(choice("no-light", words::NO_IMAGE, v.image.is_none()).on_click(cx.listener(|m, _, _, cx| m.choose(None, cx))))
                .children(c.iter().enumerate().map(|(n, rel)| {
                    let (rel, on) = (rel.clone(), v.image.as_ref() == Some(rel));
                    let (folder, file) = rel.rsplit_once('/').unwrap_or(("", &rel));
                    let folder = (!folder.is_empty()).then(|| text(folder.to_string()).flex_1().min_w_0().text_size(s(t.size_small)).quiet(t.faint));
                    choice(("light", n), file.to_string(), on).children(folder).on_click(cx.listener(move |m, _, _, cx| m.choose(Some(rel.clone()), cx)))
                }))
        });
        let far = v.image.as_ref().is_some_and(|i| outside(i) || i.starts_with('/'));
        let changed = !alike(&v, &self.saved);
        let small = |x: String, c: u32| div().text_size(s(t.size_small)).text_color(rgb(c)).child(x);
        let has = self.good.is_some();
        // Nobody is helped by one that cannot be read.
        let fit = changed && (has || v.image.is_none());
        let body = div().flex().flex_col().gap(s(8.0)).text_color(rgb(t.text))
            .children(self.wide(cx).filter(|_| self.beside && !slim))
            .child(div().flex().items_center().gap(s(6.0))
                .child(button("light-pick", "").debug_selector(|| "light-pick".into()).flex_1().min_w_0().child(text(name).flex_1().min_w_0()).child(div().flex_none().quiet(t.dim).child("▾")).on_click(cx.listener(|m, _, _, cx| m.toggle_choices(cx))))
                .child(button("light-browse", words::BROWSE).max_w(relative(0.5)).on_click(cx.listener(|m, _, w, cx| m.browse(w, cx)))))
            .children(list)
            .children(self.error.clone().map(|e| small(e, t.warn)))
            .children(far.then(|| small(words::IMAGE_OUTSIDE.into(), t.warn)))
            .child(self.slider(Part::Turn, words::TURN, v.turn / 360.0, format!("{:.0}°", v.turn), cx))
            .child(self.slider(Part::Bright, words::BRIGHT, (v.brightness - STOPS.start) / (STOPS.end - STOPS.start), if v.brightness.abs() < 0.05 { "0".into() } else { format!("{:+.1}", v.brightness) }, cx))
            .child(tick("light-back", words::BACKGROUND, v.background).debug_selector(|| "light-back".into()).when(!has, |d| d.opacity(0.4)).when(has, |d| d.on_click(cx.listener(|m, _, _, cx| {
                m.value.background = !m.value.background;
                m.changed(cx);
            }))))
            .child(div().flex().flex_wrap().gap(s(6.0))
                .child(plain("light-revert", words::REVERT).max_w_full().debug_selector(|| "light-revert".into()).when(!changed, |d| d.opacity(0.4)).when(changed, |d| d.on_click(cx.listener(|m, _, _, cx| m.revert(cx)))))
                .child(plain("light-save", words::SAVE).max_w_full().debug_selector(|| "light-save".into()).when(!fit, |d| d.opacity(0.4)).when(fit, |d| d.on_click(cx.listener(|m, _, _, cx| m.save(cx))))));
        if !self.beside {
            return body.max_w(s(420.0));
        }
        // The keys belong to the window: nothing here takes them away.
        div().flex_none().p(s(10.0)).flex().flex_col().gap(s(8.0)).text_size(s(t.size_list)).capture_any_mouse_down(|_, w, _| w.prevent_default())
            .child(body)
    }
}

/// The title of something in the column beside a model.
pub(super) fn column_head(title: &'static str, id: &'static str, close: impl Fn(&ClickEvent, &mut Window, &mut App) + 'static) -> Div {
    let t = th();
    div().flex().items_center().child(text(title).flex_1().min_w_0().font_weight(FontWeight::SEMIBOLD).text_color(rgb(t.heading))).child(icon_button(id, "close", "", false).debug_selector(move || id.into()).on_click(close))
}

impl Main {
    /// The part of the settings about it.
    pub(super) fn light_section(&self, cx: &mut Context<Self>) -> Div {
        let Some(o) = &self.open else { return div() };
        let panel = self.set_light.get_or_init(|| {
            let (main, root, saved) = (cx.entity().downgrade(), o.project.root.clone(), o.project.shared.viewer_light.clone().unwrap_or_default());
            cx.new(|cx| LightPanel::new(main, root, saved, false, cx))
        }).clone();
        let file = format!("「{}」を押したときだけ、プロジェクト直下の {SHARED} に書き込みます。プロジェクトを共有する全員に同じ光が当たります。ほかの内容は残します。", words::SAVE);
        div().flex().flex_col().gap(s(8.0))
            .child(self.head_help("3Dビューアの環境光", "light-help", &[
                "3D ビューアを開いたときの光です。HDRI（横と縦が 2:1 の hdr・exr）を選ぶと、その画像の光がモデルに当たり、映り込みます。画像を選ばないと、画像を使わない標準の光になります。",
                "明るさは 1 上げると 2 倍、1 下げると半分です。",
                &file,
                "プロジェクトの外の画像も選べますが、ほかの PC に同じ場所の画像がなければ使われません。",
            ], cx))
            .child(panel)
    }

    pub(super) fn save_light(&mut self, v: &ModelLight, cx: &mut Context<Self>) -> anyhow::Result<()> {
        let Some(o) = &mut self.open else { return Ok(()) };
        o.project.shared = clio_catalog::save_light(&o.project.root, v)?;
        self.note = Some(format!("{SHARED} に保存しました"));
        let saved = o.project.shared.viewer_light.clone().unwrap_or_default();
        let mut panels: Vec<Entity<LightPanel>> = self.set_light.get().cloned().into_iter().collect();
        panels.extend(self.models.iter().filter_map(|h| h.read_with(cx, |w: &ModelWindow, _| w.light.clone()).ok()));
        panels.into_iter().for_each(|p| p.update(cx, |p, cx| p.told(saved.clone(), cx)));
        cx.notify();
        Ok(())
    }
}
