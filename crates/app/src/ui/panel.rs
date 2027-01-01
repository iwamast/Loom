//! What is at the right of a model: one of the tabs, the list of its animations, or the keys.
use super::frame::{button, choice, text};
use super::dialog::tick_box;
use super::light::column_width;
use super::model::ModelWindow;
use super::*;
use crate::listing::{fill, thousands};
use loom_viewer::{Cmd, Count, Look, Paint, Stage, View};

const HELP_W: f32 = 272.0;

/// What can be on the surface, besides UVs laid out flat.
pub(super) fn paints(slim: bool) -> [(&'static str, &'static str, Paint); 4] {
    [("lit", words::LIT, Paint::Clay), ("materials", words::TEXTURES, Paint::Materials), ("slots", words::SLOTS, Paint::Slots), ("colors", if slim { words::COLORS_SHORT } else { words::COLORS }, Paint::Colors)]
}

#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub(super) enum Tab {
    #[default]
    Details,
    View,
    Light,
    Materials,
}

pub(super) const TABS: [(Tab, &str, &str); 4] = [(Tab::Details, "details", words::TAB_DETAILS), (Tab::View, "view", words::TAB_VIEW), (Tab::Light, "light", words::TAB_LIGHT), (Tab::Materials, "mats", words::TAB_MATERIALS)];

impl Tab {
    pub fn named(name: Option<&str>) -> Self {
        TABS.iter().find(|t| Some(t.1) == name).map_or(Self::default(), |t| t.0)
    }

    pub fn name(self) -> &'static str {
        TABS[self as usize].1
    }
}

/// Something that wants a look, and how many of it. The names of pictures are listed below it.
pub(super) enum Trouble {
    Pictures(&'static str, Vec<String>),
    Solids(usize),
    Normals(usize),
}

pub(super) fn keyed(word: &str, key: &str) -> String {
    fill(words::WITH_KEY, &[&word, &key])
}

pub(super) trait Hint {
    fn hint(self, text: impl Into<SharedString>, cx: &mut Context<ModelWindow>) -> Self;
}

impl Hint for Stateful<Div> {
    fn hint(self, text: impl Into<SharedString>, cx: &mut Context<ModelWindow>) -> Self {
        let text = text.into();
        self.on_hover(cx.listener(move |m, on: &bool, _, cx| {
            // The next one may have come before this one goes.
            if *on || m.hint.as_ref() == Some(&text) {
                m.hint = on.then(|| text.clone());
                cx.notify();
            }
        }))
    }
}

/// The mouse rests this long before a text comes.
const REST: Duration = Duration::from_millis(500);

impl ModelWindow {
    /// A help text for something in the panel. Those of GPUI would go to the left, below the picture.
    pub(super) fn tipped(&self, b: Stateful<Div>, key: (&'static str, usize), text: impl Into<SharedString>, wide: f32, cx: &mut Context<Self>) -> Stateful<Div> {
        let (t, on) = (th(), self.tipped == Some((key, true)));
        let near = on.then(|| div().absolute().left_0().top(relative(1.0)).child(deferred(anchored().anchor(Anchor::TopLeft).snap_to_window_with_margin(px(6.0)).child(
            div().mt(s(4.0)).w(s(wide - 16.0)).px(s(8.0)).py(s(4.0)).rounded(s(t.r_button)).bg(rgb(t.raised)).border_1().border_color(rgb(t.raised_edge)).shadow_md().text_size(s(t.size_small)).font_weight(FontWeight::NORMAL).text_color(rgb(t.item)).child(text.into()),
        )).with_priority(1)));
        // Gone with a click, as it would cover the list that the click is about.
        let gone = cx.listener(|m, _: &MouseDownEvent, _, cx| {
            m.tipped = None;
            cx.notify();
        });
        b.relative().children(near).on_mouse_down(MouseButton::Left, gone).on_hover(cx.listener(move |m, on: &bool, _, cx| {
            if *on {
                m.tipped = Some((key, false));
                cx.spawn(async move |this, cx| {
                    cx.background_executor().timer(REST).await;
                    let _ = this.update(cx, |m, cx| if m.tipped == Some((key, false)) {
                        m.tipped = Some((key, true));
                        cx.notify();
                    });
                })
                .detach();
            } else if m.tipped.is_some_and(|t| t.0 == key) {
                m.tipped = None;
                cx.notify();
            }
        }))
    }
}

/// One of several of which exactly one is chosen. `off`: it is not there to be chosen now, and only its word says so, as
/// the frame belongs to all of them.
pub(super) fn segment(id: impl Into<ElementId>, word: impl Into<SharedString>, on: bool, off: bool) -> (Stateful<Div>, bool) {
    let t = th();
    let d = div().id(id).h(s(24.0)).min_w_0().px(s(9.0)).flex().items_center().justify_center().text_size(s(t.size_list))
        .bg(rgb(if on { t.selected } else { t.raised })).text_color(rgb(if on { t.strong } else { t.item }))
        .when(!off, |d| d.cursor_pointer()).when(!off && !on, |d| d.group(LIT).hover(|x| x.bg(rgb(t.hover))))
        .child(text(word).min_w_0().when(off, |d| d.opacity(0.4)));
    (d, on)
}

/// Segments side by side in one frame, as they belong together. Narrower than its words, it cuts them short.
pub(super) fn joined(parts: Vec<(Stateful<Div>, bool)>) -> Div {
    let (t, on) = (th(), parts.iter().map(|p| p.1).collect::<Vec<_>>());
    let edge = |on: bool| rgb(if on { t.accent } else { t.raised_edge });
    let mut all = div().min_w_0().max_w_full().flex();
    for (n, (part, _)) in parts.into_iter().enumerate() {
        if n > 0 {
            all = all.child(div().flex_none().w(px(1.0)).h(s(24.0)).bg(edge(on[n - 1] || on[n])));
        }
        all = all.child(part.border_t_1().border_b_1().border_color(edge(on[n]))
            .when(n == 0, |d| d.border_l_1().rounded_l(s(t.r_button))).when(n + 1 == on.len(), |d| d.border_r_1().rounded_r(s(t.r_button))));
    }
    all
}

/// Something that is on or off by itself: the box of the settings and of the light, with less room around it. Unlike
/// there, the keyboard never stays on it, as the keys belong to the model.
pub(super) fn check(id: impl Into<ElementId>, word: &'static str, on: bool) -> Stateful<Div> {
    let t = th();
    div().id(id).max_w_full().h(s(24.0)).px(s(4.0)).flex().items_center().gap(s(6.0)).rounded(s(t.r_button)).cursor_pointer().group(LIT).hover(|x| x.bg(rgb(t.hover)))
        .text_size(s(t.size_list)).text_color(rgb(t.item)).child(div().flex_none().child(tick_box(on))).child(text(word).min_w_0())
}

/// What is open, among buttons.
pub(super) fn lit(b: Stateful<Div>, on: bool) -> Stateful<Div> {
    b.when(on, |b| b.bg(rgb(th().selected)).border_color(rgb(th().accent)))
}

pub(super) fn dot() -> Div {
    div().size(s(6.0)).rounded(s(3.0)).bg(rgb(th().warn))
}

fn part(title: &'static str) -> Div {
    div().flex_none().flex().flex_col().gap(s(4.0)).child(head(title))
}

fn head(title: &'static str) -> Div {
    let t = th();
    div().flex().items_center().min_h(s(20.0)).text_size(s(t.size_small)).font_weight(FontWeight::SEMIBOLD).text_color(rgb(t.heading)).child(text(title).flex_1().min_w_0())
}

/// Words may get longer than they are.
fn row() -> Div {
    div().flex().flex_wrap().gap(s(4.0))
}

fn fact(name: impl Into<SharedString>, value: String, below: bool) -> Div {
    let t = th();
    div().flex().when(below, |d| d.flex_col()).when(!below, |d| d.justify_between().gap(s(8.0))).text_size(s(t.size_small))
        .child(div().flex_none().max_w_full().quiet(t.faint).child(name.into())).child(div().min_w_0().text_color(rgb(t.item)).child(value))
}

impl ModelWindow {
    /// How much is seen of the model at the level of now.
    pub(super) fn count(&self) -> Option<Count> {
        let i = self.info.as_ref()?;
        Some(i.lods.iter().find(|c| c.level == self.stage.lod).cloned().unwrap_or_else(|| Count {
            triangles: i.triangles, vertices: i.vertices, parts: i.parts, materials: i.materials, uv_sets: i.uv_sets, size: i.size.unwrap_or_default(), blunt: i.blunt, ..Default::default()
        }))
    }

    /// What is wrong with a collision.
    fn marks(&self, n: usize) -> Vec<&'static str> {
        let lonely = self.info.as_ref().and_then(|i| i.solids.get(n)).is_some_and(|s| s.lonely);
        let (open, dented) = self.flaws.get(n).copied().unwrap_or_default();
        [(open, words::OPEN), (dented, words::DENTED), (lonely, words::LONELY)].into_iter().filter(|m| m.0).map(|m| m.1).collect()
    }

    pub(super) fn troubles(&self) -> Vec<Trouble> {
        let mut v: Vec<Trouble> = self.lacking().into_iter().map(|(w, names)| Trouble::Pictures(w, names)).collect();
        let bad = (0..self.info.as_ref().map_or(0, |i| i.solids.len())).filter(|&n| !self.marks(n).is_empty()).count();
        v.extend((bad > 0).then_some(Trouble::Solids(bad)));
        v.extend(self.count().filter(|c| c.blunt > 0).map(|c| Trouble::Normals(c.blunt as usize)));
        v
    }

    pub(super) fn turn_to(&mut self, tab: Tab, cx: &mut Context<Self>) {
        self.tab = tab;
        self.arrange(true, cx);
    }

    /// Opens or closes the panel, and remembers that.
    pub(super) fn arrange(&mut self, open: bool, cx: &mut Context<Self>) {
        (self.panel, self.playing.listed, self.tipped) = (open, false, None);
        self.close_help();
        let tab = self.tab.name().to_string();
        let _ = self.main.update(cx, |m, _| (m.layout.model_panel, m.layout.model_tab) = (open, Some(tab)));
        cx.notify();
    }

    /// Whether anything is beside the picture.
    pub(super) fn beside(&self) -> bool {
        self.panel || self.helping() || self.listing()
    }

    fn switch(&self, id: &'static str, word: &'static str, on: bool, f: fn(&mut Stage), cx: &mut Context<Self>) -> Stateful<Div> {
        check(id, word, on).debug_selector(move || id.into()).on_click(cx.listener(move |m, _, _, cx| m.change(f, cx)))
    }

    fn details(&self, cx: &mut Context<Self>) -> Div {
        let t = th();
        let all = self.troubles();
        let mut troubles = (!all.is_empty()).then(|| div().flex_none().flex().flex_col().gap(s(2.0)));
        for (n, x) in all.into_iter().enumerate() {
            let (word, count) = match &x {
                Trouble::Pictures(w, v) => (*w, v.len()),
                Trouble::Solids(n) => (words::BAD_SOLIDS, *n),
                Trouble::Normals(n) => (words::NO_LENGTH, *n),
            };
            let (names, solids) = match x {
                Trouble::Pictures(_, v) => (Some(v), false),
                x => (None, matches!(x, Trouble::Solids(_))),
            };
            let listed = names.is_some();
            troubles = troubles.map(|d| d
                .child(div().id(("trouble", n)).debug_selector(move || format!("trouble-{n}")).flex().items_center().gap(s(6.0)).min_h(s(24.0)).px(s(6.0)).rounded(s(t.r_button)).cursor_pointer().text_size(s(t.size_small)).text_color(rgb(t.warn))
                    .bg(rgba(t.warn << 8 | 0x1c)).hover(|d| d.bg(rgba(t.warn << 8 | 0x38)))
                    .child(div().flex_none().child("⚠")).child(div().flex_1().min_w_0().child(word)).child(div().flex_none().child(thousands(count as u64)))
                    .on_click(cx.listener(move |m, _, _, cx| {
                        if listed {
                            m.named = (m.named != Some(word)).then_some(word);
                            return cx.notify();
                        }
                        // Where one sees it, with it to be seen.
                        m.change(|s| if solids { s.solids = true } else { s.normals = true }, cx);
                        m.turn_to(Tab::View, cx);
                    })))
                .children(names.filter(|_| self.named == Some(word)).map(|v| div().px(s(6.0)).pb(s(4.0)).flex().flex_col().text_size(s(t.size_small)).text_color(rgb(t.item)).children(v.into_iter().map(|n| div().child(n))))));
        }
        let model = self.info.as_ref().zip(self.count()).map(|(i, c)| {
            // What belongs together stands together: how large, how heavy, and what it is made of.
            let numbers = [
                [(if i.lods.is_empty() { words::TRIANGLES.to_string() } else { fill(words::TRIANGLES_LOD, &[&c.level]) }, c.triangles), (words::CURVES.into(), i.curves as u64), (words::POINTS.into(), i.points), (words::VERTICES.into(), if i.points == c.vertices { 0 } else { c.vertices })].to_vec(),
                [(words::MATERIALS.to_string(), c.materials as u64), (words::UV_SETS.into(), c.uv_sets as u64)].to_vec(),
                [(words::PARTS.to_string(), c.parts as u64), (words::BONE_COUNT.into(), i.bones as u64), (words::SOLID_COUNT.into(), i.solids.len() as u64)].to_vec(),
            ];
            let numbers = numbers.map(|g| g.into_iter().filter(|n| n.1 > 0).map(|(w, n)| fact(w, thousands(n), false)).collect::<Vec<_>>());
            let size = i.size.map(|_| c.size).into_iter().flat_map(|s| {
                let (f, unit) = if s.iter().all(|v| *v < 1.0) { (100.0, "cm") } else { (1.0, "m") };
                [words::WIDTH, words::HEIGHT, words::DEPTH].into_iter().zip(s).map(move |(w, v)| {
                    let v = v * f;
                    fact(w, if v >= 100.0 { format!("{v:.0} {unit}") } else { format!("{v:.2} {unit}") }, false)
                })
            });
            let groups = [size.collect::<Vec<_>>()].into_iter().chain(numbers).filter(|g| !g.is_empty());
            part(words::MODEL).child(div().flex().flex_col().gap(s(12.0)).children(groups.map(|g| div().flex().flex_col().gap(s(4.0)).children(g))))
                .children((!i.meters && i.size.is_some()).then(|| div().text_size(s(t.size_small)).text_color(rgb(t.warn)).child(words::NO_UNIT)))
        });
        let i = &self.item;
        let name = i.path.file_name().map_or(String::new(), |n| n.to_string_lossy().into_owned());
        div().flex().flex_col().gap(s(12.0)).children(troubles).children(model).child(part(words::FILE)
            .child(fact(words::NAME, name, true)).child(fact(words::FOLDER, i.folder.clone(), true)).child(fact(words::SIZE, listing::file_size(i.size), false)).child(fact(words::CHANGED, local_time(i.mtime), false)))
    }

    fn display(&self, wide: f32, cx: &mut Context<Self>) -> Div {
        let (t, st) = (th(), &self.stage);
        // This says nothing about UVs laid out flat.
        let flat = st.look == Look::Uv;
        let views = [(View::Persp, words::PERSP), (View::Top, words::TOP), (View::Front, words::FRONT), (View::Side, words::SIDE)].into_iter().enumerate().map(|(n, (view, word))| {
            let (d, on) = segment(("view", n), word, st.view == view, false);
            (self.tipped(d.debug_selector(move || format!("view-{n}")), ("view", n), keyed(word, &(n + 4).to_string()), wide, cx).on_click(cx.listener(move |m, _, _, cx| m.change(|s| s.view = view, cx))), on)
        }).collect();
        let focus = self.tipped(button("focus", words::FOCUS).max_w_full(), ("focus", 0), keyed(words::FOCUS, "F"), wide, cx).on_click(cx.listener(|m, _, _, _| m.send(&Cmd::Fit)));
        // The boxes stand below the title, and not the room around them.
        let boxes = || row().ml(s(-4.0));
        let aids = boxes()
            .child(self.tipped(self.switch("grid", words::GRID, st.grid, |s| s.grid = !s.grid, cx), ("grid", 0), keyed(words::GRID, "G"), wide, cx))
            // They are written on the grid.
            .child(self.tipped(self.switch("numbers", words::NUMBERS, st.numbers, |s| s.numbers = !s.numbers, cx).when(!st.grid, |b| b.opacity(0.4)), ("numbers", 0), keyed(words::NUMBERS, "N"), wide, cx))
            .child(self.tipped(self.switch("person", words::PERSON, st.person, |s| s.person = !s.person, cx), ("person", 0), keyed(words::PERSON, "H"), wide, cx));
        let solids = self.info.as_ref().map_or(&[][..], |i| &i.solids);
        let checks = boxes()
            .child(self.tipped(self.switch("normals", words::NORMALS, st.normals, |s| s.normals = !s.normals, cx), ("normals", 0), words::NORMALS_TIP, wide, cx))
            .child(self.tipped(self.switch("backs", words::BACKS, st.backs, |s| s.backs = !s.backs, cx), ("backs", 0), words::BACKS_TIP, wide, cx))
            .child(self.tipped(self.switch("pivots", words::PIVOTS, st.pivots, |s| s.pivots = !s.pivots, cx), ("pivots", 0), words::PIVOTS_TIP, wide, cx))
            .child(match solids.is_empty() {
                true => self.tipped(check("solids", words::SOLIDS, false).debug_selector(|| "solids".into()).opacity(0.4), ("solids", 0), words::NO_SOLIDS, wide, cx),
                false => self.tipped(self.switch("solids", words::SOLIDS, st.solids, |s| s.solids = !s.solids, cx), ("solids", 0), words::SOLIDS_TIP, wide, cx),
            });
        // None is marked while something else is on the surface. The one of before comes back with the colours.
        let seen = st.paint == Paint::Colors && !flat;
        let channels = self.colored().then(|| {
            part(words::CHANNEL).child(div().flex().child(joined([words::RGB, words::R, words::G, words::B, words::A].into_iter().enumerate().map(|(n, word)| {
                let (d, on) = segment(("channel", n), word, seen && st.channel == n as u8, false);
                (d.debug_selector(move || format!("channel-{n}")).on_click(cx.listener(move |m, _, _, cx| {
                    m.stage.channel = n as u8;
                    m.paint(Paint::Colors, cx);
                })), on)
            }).collect())))
        });
        let small = |x: String| div().ml_auto().flex_none().text_size(s(t.size_small)).quiet(t.faint).child(x);
        let lods = self.info.as_ref().filter(|i| !i.lods.is_empty()).map(|i| part(words::LODS).children(i.lods.iter().map(|c| {
            let level = c.level;
            choice(("lod", level as usize), fill(words::LOD, &[&level]), level == st.lod).debug_selector(move || format!("lod-{level}")).child(small(fill(words::LOD_TRIANGLES, &[&thousands(c.triangles)])))
                .on_click(cx.listener(move |m, _, _, cx| m.change(|s| s.lod = level, cx)))
        })));
        let list = (!solids.is_empty()).then(|| part(words::SOLID_LIST).children(solids.iter().enumerate().map(|(n, x)| {
            let marks = self.marks(n);
            self.tipped(div().id(("solid", n)).flex().flex_col().px(s(8.0)).py(s(1.0)).text_size(s(t.size_small)), ("solid", n), x.name.clone(), wide, cx)
                .child(text(x.name.clone()).text_color(rgb(t.item))).when(!marks.is_empty(), |d| d.child(div().text_color(rgb(t.warn)).child(marks.join(words::H_AND))))
        })));
        let dim = move |d: Div| d.when(flat, |d| d.opacity(0.4));
        div().flex().flex_col().gap(s(12.0))
            .child(dim(part(words::VIEWPOINT).child(row().gap(s(8.0)).child(joined(views)).child(focus))))
            .child(dim(part(words::AIDS).child(aids)))
            .child(dim(part(words::CHECKS).child(checks)))
            .children(channels).children(lods).children(list)
    }

    fn tabs(&self, cx: &mut Context<Self>) -> Div {
        let t = th();
        let warn = !self.troubles().is_empty();
        div().flex_none().h(s(32.0)).flex().border_b_1().border_color(rgb(t.edge)).children(TABS.into_iter().map(|(tab, id, word)| {
            let on = self.tab == tab;
            div().id(id).debug_selector(move || format!("tab-{id}")).flex_auto().min_w_0().h_full().flex().items_center().justify_center().gap(s(4.0)).px(s(4.0)).cursor_pointer().group(LIT)
                .border_t_2().border_color(if on { rgb(t.accent) } else { rgba(0) }).text_size(s(t.size_list))
                .when(on, |d| d.text_color(rgb(t.strong)).font_weight(FontWeight::SEMIBOLD)).when(!on, |d| d.quiet(t.dim).hover(|x| x.bg(rgb(t.hover))))
                .child(text(word).min_w_0()).children((warn && tab == Tab::Details).then(|| dot().flex_none())).children((tab == Tab::Materials).then(|| self.mats_dot()).flatten())
                .on_click(cx.listener(move |m, _, _, cx| m.turn_to(tab, cx)))
        }))
    }

    /// Beside the picture.
    pub(super) fn column(&self, window: &Window, cx: &mut Context<Self>) -> Option<Div> {
        if !self.beside() {
            return None;
        }
        let t = th();
        let frame = |w: f32| div().w(s(w)).flex_none().h_full().flex().flex_col().border_l_1().border_color(rgb(t.edge)).bg(t.sheer(t.side, 0.0));
        let scroll = |id: &'static str| div().id(id).flex_1().min_h_0().overflow_y_scroll();
        if self.helping() {
            return Some(frame(HELP_W).child(scroll("model-help").child(help())));
        }
        let wide = column_width(window);
        let c = frame(wide);
        if let Some(list) = self.take_list(wide, cx) {
            return Some(c.child(scroll("model-takes").child(list)));
        }
        Some(c.child(self.tabs(cx)).child(match self.tab {
            Tab::Details => scroll("model-details").p(s(10.0)).child(self.details(cx)),
            Tab::View => scroll("model-view").p(s(10.0)).child(self.display(wide, cx)),
            Tab::Light => scroll("model-light").child(self.light.clone()),
            Tab::Materials => scroll("model-mats").p(s(10.0)).child(self.materials(window, cx)),
        }))
    }
}

fn help() -> Div {
    use words::*;
    let t = th();
    let part = |title: &'static str, rows: Vec<(&'static str, String)>| {
        div().flex().flex_col().gap(s(4.0))
            .child(div().font_weight(FontWeight::SEMIBOLD).text_color(rgb(t.heading)).child(title))
            .children(rows.into_iter().map(|(k, v)| div().flex().gap(s(8.0)).child(div().w(s(108.0)).flex_none().text_color(rgb(t.item)).child(k)).child(div().flex_1().min_w_0().quiet(t.dim).child(v))))
    };
    let all = |w: &[&str]| w.join(H_AND);
    let one = |w: &[(&'static str, &str)]| w.iter().map(|(k, v)| (*k, v.to_string())).collect::<Vec<_>>();
    div().flex().flex_col().gap(s(12.0)).p(s(12.0)).text_size(s(t.size_small))
        .child(part(H_VIEWPOINT, one(&[(H_LEFT, H_LEFT_DOES), (H_ALT_LEFT, H_PAN), (H_MIDDLE, H_PAN), (H_WHEEL, H_WHEEL_DOES), (H_ALT_RIGHT, H_ALT_RIGHT_DOES), (H_SHIFT_RIGHT, H_SHIFT_RIGHT_DOES), ("F", FOCUS)])))
        .child(part(H_FLY, one(&[(H_RIGHT, H_RIGHT_DOES), (H_WASD, H_WASD_DOES), ("Q E", H_QE_DOES), (H_WHEEL, H_FLY_WHEEL_DOES)])))
        .child(part(H_SHOW, vec![("1  3", all(&[LIT, UV])), ("2", WIRE.into()), ("4  5  6  7", all(&[PERSP, TOP, FRONT, SIDE])), ("G", GRID.into()), ("N", NUMBERS.into()), ("H", PERSON.into())]))
        .child(part(TAKES, vec![("Space", all(&[PLAY, STOP])), (",  .", all(&[FRAME_BACK, FRAME_NEXT]))]))
        .child(part(H_FILES, vec![("←  →", all(&[BEFORE, AFTER])), ("F1", HELP_TIP.into()), ("Esc", H_CLOSE.into())]))
        .child(div().quiet(t.faint).child(H_NOTE))
}
