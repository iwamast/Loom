//! What else belongs to the picture on a material: the others of its set, what is in each of them, and the tab of the
//! window of a model where that can be changed.
use super::frame::{button, choice, text};
use super::light::column_width;
use super::model::ModelWindow;
use super::panel::{dot, joined, segment};
use super::skins::{name_text, path_text};
use super::*;
use crate::listing::fill;
use loom_catalog::{EndRow, Ends, Holds, Source, sources, with_end};
use loom_viewer::{Channel, Cover, Fabric, Info, Look, Paint};

const LETTERS: [&str; 4] = ["R", "G", "B", "A"];
/// A surface without a picture: about what it has in "Lit".
const PLAIN: [u8; 3] = [206, 203, 198];

/// One picture of a set.
#[derive(Clone, Debug, PartialEq)]
pub(super) struct Sheet {
    pub path: PathBuf,
    pub name: String,
    key: u64,
    online: bool,
    /// What the table says. None: it does not know that end.
    pub row: Option<EndRow>,
    /// The end of its name.
    end: String,
}

#[derive(Clone, Debug, PartialEq)]
pub(super) struct Kit {
    folder: String,
    pub sheets: Vec<Sheet>,
    /// The one that the material names itself.
    own: usize,
}

/// What somebody has said about a picture by hand.
pub(super) struct Edit {
    pub row: EndRow,
    pub input: Entity<input::TextInput>,
    error: Option<String>,
}

pub(super) type Said = HashMap<PathBuf, EndRow>;

/// The state of the tab. What was said by hand goes for one model, until the window is closed.
#[derive(Default)]
pub(super) struct Mats {
    at: usize,
    listed: bool,
    /// Of which picture, and of which of its channels, the list is open.
    menu: Option<(usize, usize)>,
    pub edits: HashMap<(String, PathBuf), Edit>,
}

impl Mats {
    pub fn said(&self, rel: &str) -> Said {
        self.edits.iter().filter(|e| e.0.0 == rel).map(|(k, e)| (k.1.clone(), e.row.clone())).collect()
    }

    pub fn another_model(&mut self) {
        (self.at, self.listed, self.menu) = (0, false, None);
    }
}

impl Kit {
    fn row(&self, n: usize, said: &Said) -> Option<EndRow> {
        said.get(&self.sheets[n].path).or(self.sheets[n].row.as_ref()).cloned()
    }

    /// Where everything comes from. What is not read is not there.
    fn sources(&self, said: &Said) -> HashMap<Holds, Source> {
        let rows: Vec<EndRow> = (0..self.sheets.len()).map(|n| self.row(n, said).filter(|_| !self.sheets[n].online).unwrap_or_default()).collect();
        sources(&rows, Some(self.own), |at, h| said.get(&self.sheets[at].path).is_some_and(|r| r.channels.contains(&h)))
    }

    /// Pictures that somebody has to say something about.
    fn strays(&self, said: &Said) -> Vec<usize> {
        (0..self.sheets.len()).filter(|n| self.row(*n, said).is_none()).collect()
    }

    /// For the viewer. `file` gives a picture its number. Also what comes in place of the picture of the material.
    pub fn fabric(&self, said: &Said, mut file: impl FnMut(&Sheet) -> usize) -> (Fabric, Option<Cover>) {
        let from = self.sources(said);
        let mut at = |h: Holds| from.get(&h).map(|x| (file(&self.sheets[x.at]), x));
        let cover = match from.get(&Holds::BaseColor) {
            Some(x) if x.at == self.own => None,
            Some(_) => at(Holds::BaseColor).map(|x| Cover::Picture(x.0)),
            None => Some(Cover::Color(PLAIN)),
        };
        let row = |x: &Source| self.row(x.at, said).unwrap_or_default();
        let mut channel = |h: Holds| at(h).map(|(file, x)| Channel { file, channel: x.channel as u8, inverted: row(x).inverted[x.channel] });
        let (rough, metal, ao, opacity) = (channel(Holds::Roughness), channel(Holds::Metallic), channel(Holds::Ao), channel(Holds::Opacity));
        let normal = at(Holds::Normal).map(|(file, x)| (file, row(x).opengl));
        (Fabric { normal, rough, metal, ao, opacity, glow: at(Holds::Emissive).map(|x| x.0) }, cover)
    }
}

impl Main {
    /// For each of these pictures what is with it in its folder. Nothing is known about those outside of the project.
    pub(super) fn kits(&self, bases: &[Option<PathBuf>]) -> Vec<Option<Kit>> {
        let Some(root) = self.open.as_ref().map(|o| o.project.root.clone()) else { return vec![] };
        let mut known: HashMap<&PathBuf, Option<Kit>> = HashMap::new();
        bases.iter().map(|b| {
            let b = b.as_ref()?;
            known.entry(b).or_insert_with(|| self.kit(&crate::pictures::inside(b, &root)?)).clone()
        }).collect()
    }

    fn kit(&self, rel: &str) -> Option<Kit> {
        let e = self.entries.get(rel).or_else(|| self.entries.values().find(|e| e.rel.eq_ignore_ascii_case(rel)))?;
        let all = listing::children(&self.entries, e.parent());
        let own = all.iter().position(|x| x.rel == e.rel)?;
        let kin = self.ends.kin(&all, own);
        let project = &self.open.as_ref()?.project;
        let sheet = |p: &loom_catalog::Part, stray: bool| {
            let e = all[p.at];
            let row = self.ends.row(p.row).cloned().or((!stray).then(EndRow::plain));
            // What the material shows is its colour, whatever it is called.
            let row = if p.at == own { row.filter(|r| r.channels.contains(&Holds::BaseColor)).or(Some(EndRow::plain())) } else { row };
            let end = self.ends.end_of(e.name()).map(str::to_string).unwrap_or_else(|| {
                let rest = &e.rel[p.common..];
                rest.rsplit_once('.').map_or(rest, |r| r.0).to_string()
            });
            Sheet { path: project.abs(&e.rel), name: e.name().into(), key: e.key, online: e.online, row, end }
        };
        let sheets: Vec<Sheet> = kin.parts.iter().map(|p| sheet(p, false)).chain(kin.strays.iter().map(|p| sheet(p, true))).collect();
        let own = kin.parts.iter().position(|p| p.at == own)?;
        Some(Kit { folder: e.parent().into(), sheets, own })
    }

    /// Takes a rule for one end into the table of the project.
    pub(super) fn save_end(&mut self, end: &str, what: &EndRow, cx: &mut Context<Self>) -> anyhow::Result<()> {
        let rows = with_end(&self.ends.rows, end, what);
        // The settings may be open, with something in them that is not saved.
        let fresh = self.ends_as_saved(cx);
        self.store_ends(&rows)?;
        if fresh {
            self.fill_ends(cx);
        }
        self.relist();
        cx.notify();
        Ok(())
    }
}

/// Whether a rule for this end would say that about the picture, and not one for a longer end.
fn fits(rows: &[EndRow], end: &str, name: &str, what: &EndRow) -> bool {
    Ends::new(with_end(rows, end, what)).row_of(name).is_some_and(|r| r.says(what) && r.ends.iter().any(|e| e.eq_ignore_ascii_case(end)))
}

impl ModelWindow {
    fn kit_of(&self, n: usize) -> Option<&Kit> {
        self.sought.kits.get(n)?.as_ref()
    }

    /// Materials with pictures that the table does not know.
    pub(super) fn unsaid(&self) -> Vec<usize> {
        let said = self.mats.said(&self.item.rel);
        self.sought.kits.iter().enumerate().filter(|(_, k)| k.as_ref().is_some_and(|k| !k.strays(&said).is_empty())).map(|k| k.0).collect()
    }

    /// Says by hand what is in a picture of the material that is chosen.
    pub(super) fn say(&mut self, n: usize, f: impl FnOnce(&mut EndRow), cx: &mut Context<Self>) {
        self.mats.menu = None;
        let Some((kit, sheet)) = self.kit_of(self.mats.at).and_then(|k| Some((k.clone(), k.sheets.get(n)?.clone()))) else { return };
        let mut row = kit.row(n, &self.mats.said(&self.item.rel)).unwrap_or_default();
        f(&mut row);
        let key = (self.item.rel.clone(), sheet.path.clone());
        if sheet.row.as_ref().is_some_and(|r| r.says(&row)) {
            self.mats.edits.remove(&key);
        } else if let Some(e) = self.mats.edits.get_mut(&key) {
            (e.row, e.error) = (row, None);
        } else {
            let input = cx.new(input::TextInput::new);
            input.update(cx, |i, cx| i.set_text(&sheet.end, cx));
            cx.subscribe(&input, |_, _, _: &input::Changed, cx| cx.notify()).detach();
            self.mats.edits.insert(key, Edit { row, input, error: None });
        }
        self.dress();
        cx.notify();
    }

    pub(super) fn unsay(&mut self, path: PathBuf, cx: &mut Context<Self>) {
        self.mats.edits.remove(&(self.item.rel.clone(), path));
        self.dress();
        cx.notify();
    }

    /// Makes what was said by hand a rule for all pictures with that end.
    pub(super) fn save_said(&mut self, n: usize, window: &mut Window, cx: &mut Context<Self>) {
        let Some(sheet) = self.kit_of(self.mats.at).and_then(|k| k.sheets.get(n)).cloned() else { return };
        let key = (self.item.rel.clone(), sheet.path.clone());
        let Some((row, end)) = self.mats.edits.get(&key).map(|e| (e.row.clone(), e.input.read(cx).text().trim().to_string())) else { return };
        let done = self.main.update(cx, |m, cx| if fits(&m.ends.rows, &end, &sheet.name, &row) { m.save_end(&end, &row, cx).map(|_| true) } else { Ok(false) });
        match done {
            Ok(Ok(true)) => {
                // The table says it now, also for other models.
                self.mats.edits.retain(|k, e| k.1 != sheet.path || !e.row.says(&row));
                window.focus(&self.focus, cx);
                self.find_kits(cx);
            }
            Ok(Err(e)) => if let Some(x) = self.mats.edits.get_mut(&key) { x.error = Some(format!("{e:#}")) },
            _ => {}
        }
        cx.notify();
    }

    /// Whether a key belongs to one of the boxes of the tab.
    pub(super) fn key_in_mats(&mut self, e: &KeyDownEvent, window: &mut Window, cx: &mut Context<Self>) -> bool {
        let Some((path, busy)) = self.mats.edits.iter().find(|(_, e)| e.input.read(cx).focus.is_focused(window)).map(|(k, e)| (k.1.clone(), e.input.read(cx).composing())) else { return false };
        match e.keystroke.key.as_str() {
            "escape" if !busy => window.focus(&self.focus, cx),
            "enter" if !busy => if let Some(n) = self.kit_of(self.mats.at).and_then(|k| k.sheets.iter().position(|s| s.path == path)) { self.save_said(n, window, cx) },
            _ => {}
        }
        true
    }

    /// One channel of a picture, with a list of what can be in it.
    fn said_cell(&self, n: usize, channel: usize, row: Option<&EndRow>, used: bool, wide: f32, cx: &mut Context<Self>) -> Div {
        let t = th();
        let (now, inverted) = row.map_or((Holds::Nothing, false), |r| (r.channels[channel], r.inverted[channel]));
        let letters = if channel == 0 && row.is_some_and(|r| r.color().is_some()) { "RGB" } else { LETTERS[channel] };
        let word = match row {
            None if channel == 0 => words::SAY_WHAT.to_string(),
            _ if inverted => fill(words::INVERTED, &[&now.name()]),
            _ => now.name().to_string(),
        };
        let open = self.mats.menu == Some((n, channel));
        let list = open.then(|| {
            let mut rows: Vec<AnyElement> = Holds::ALL.into_iter().filter(|h| channel == 0 || !h.is_color()).enumerate().map(|(i, h)| {
                choice(("say", i), h.name(), row.is_some() && h == now).debug_selector(move || format!("say-{i}")).on_click(cx.listener(move |m, _, _, cx| m.say(n, |r| r.hold(channel, h), cx))).into_any_element()
            }).collect();
            if now != Holds::Nothing && !now.is_color() {
                rows.push(div().h(px(1.0)).my(s(4.0)).bg(rgb(t.raised_edge)).into_any_element());
                rows.push(choice("say-inverted", words::INVERT, inverted).on_click(cx.listener(move |m, _, _, cx| m.say(n, |r| r.inverted[channel] = !r.inverted[channel], cx))).into_any_element());
            }
            // No wider than the panel: nothing can be over the model.
            let list = div().id("say-list").occlude().w(s(150f32.min(wide - 20.0))).max_h(s(300.0)).overflow_y_scroll().py(s(4.0)).bg(rgb(t.raised)).border_1().border_color(rgb(t.raised_edge)).rounded(s(t.r_band)).shadow_lg().text_color(rgb(t.item))
                .on_mouse_down_out(cx.listener(move |m, _, _, cx| {
                    // The click may be on the same button, which is not to open it again.
                    if m.mats.menu == Some((n, channel)) {
                        m.mats.menu = None;
                        m.menu_shut = Some((n, channel));
                        cx.notify();
                    }
                })).children(rows);
            div().absolute().top(s(25.0)).left_0().child(deferred(anchored().anchor(Anchor::TopLeft).snap_to_window_with_margin(px(6.0)).child(list)).with_priority(1))
        });
        let quiet = now == Holds::Nothing && row.is_some();
        div().relative().flex_1().min_w(s(if quiet { 84.0 } else if inverted { 170.0 } else { 112.0 })).child(button(("said", n * 4 + channel), "").debug_selector(move || format!("said-{n}-{channel}")).w_full().px(s(6.0)).gap(s(5.0))
            .child(div().flex_none().text_size(s(t.size_tiny)).quiet(t.faint).child(letters))
            .child(text(word).flex_1().min_w_0().text_size(s(t.size_small)).text_color(rgb(if quiet { t.mute } else if used { t.item } else { t.faint })).when(!used && !quiet, |d| d.line_through()))
            .child(div().flex_none().quiet(t.dim).child("▾"))
            .on_click(cx.listener(move |m, _, _, cx| {
                let shut = m.menu_shut.take() == Some((n, channel));
                m.mats.menu = (!shut).then_some((n, channel));
                cx.notify();
            }))).children(list)
    }

    /// A picture: its name, what is in it, and what of that is seen.
    fn sheet(&self, kit: &Kit, n: usize, said: &Said, from: &HashMap<Holds, Source>, wide: f32, cx: &mut Context<Self>) -> Div {
        let (t, x) = (th(), &kit.sheets[n]);
        let row = kit.row(n, said);
        let used = |c: usize| match row.as_ref().map(|r| r.channels[c]) {
            // Said below, as nothing else is there instead.
            None | Some(Holds::Nothing | Holds::Height | Holds::Specular) => true,
            Some(h) => x.online || from.get(&h).is_some_and(|s| (s.at, s.channel) == (n, c)),
        };
        let color = row.as_ref().and_then(EndRow::color);
        let cells: Vec<Div> = if row.is_none() { vec![0] } else if color.is_some() { vec![0, 3] } else { vec![0, 1, 2, 3] }.into_iter().map(|c| self.said_cell(n, c, row.as_ref(), used(c), wide, cx)).collect();
        let ways = (color == Some(Holds::Normal)).then(|| joined([(words::DIRECTX, false), (words::OPENGL, true)].map(|(word, gl)| {
            let (d, on) = segment(("green", n * 2 + usize::from(gl)), word, row.as_ref().is_some_and(|r| r.opengl == gl), false);
            (d.debug_selector(move || format!("green-{n}-{word}")).on_click(cx.listener(move |m, _, _, cx| m.say(n, |r| r.opengl = gl, cx))), on)
        }).into()));
        let holds: Vec<(usize, Holds)> = row.iter().flat_map(|r| r.channels.into_iter().enumerate()).filter(|c| c.1 != Holds::Nothing).collect();
        let mut notes: Vec<String> = holds.iter().filter(|c| !used(c.0)).filter_map(|c| {
            let other = &kit.sheets[from.get(&c.1)?.at];
            Some(fill(words::TAKEN_FROM, &[&c.1.name(), if other.end.is_empty() || from[&c.1].at == n { &other.name } else { &other.end }]))
        }).collect();
        let idle: Vec<&str> = holds.iter().filter(|c| matches!(c.1, Holds::Height | Holds::Specular)).map(|c| c.1.name()).collect();
        if !idle.is_empty() {
            notes.push(fill(words::NOT_DRAWN, &[&idle.join("・")]));
        }
        let error = self.sought.error_of(&x.path).or_else(|| x.online.then(|| words::PIC_ONLINE.to_string()));
        let edit = self.mats.edits.get(&(self.item.rel.clone(), x.path.clone())).map(|e| {
            let end = e.input.read(cx).text().trim().to_string();
            let fit = self.main.read_with(cx, |m, _| fits(&m.ends.rows, &end, &x.name, &e.row)).unwrap_or(false);
            let path = x.path.clone();
            let save = button(("keep-said", n), words::SAVE_END).debug_selector(move || format!("keep-{n}")).max_w_full();
            let save = if fit { save.on_click(cx.listener(move |m, _, w, cx| m.save_said(n, w, cx))) } else { save.opacity(0.4) };
            div().flex().flex_col().gap(s(4.0)).pt(s(4.0)).border_t_1().border_color(rgb(t.raised_edge))
                .child(div().flex().items_center().gap(s(6.0)).text_size(s(t.size_small)).child(div().flex_none().quiet(t.faint).child(words::END))
                    .child(div().flex_1().min_w_0().h(s(24.0)).px(s(6.0)).rounded(s(t.r_button)).bg(rgb(t.field)).border_1().border_color(rgb(t.raised_edge)).text_size(s(t.size_list)).child(e.input.clone())))
                .children((!fit).then(|| div().text_size(s(t.size_small)).text_color(rgb(t.warn)).child(words::END_UNFIT)))
                .children(e.error.clone().map(|e| div().text_size(s(t.size_small)).text_color(rgb(t.bad)).child(e)))
                .child(div().flex().flex_wrap().gap(s(4.0)).child(save)
                    .child(button(("unsay", n), words::UNDO_SAID).debug_selector(move || format!("unsay-{n}")).max_w_full().on_click(cx.listener(move |m, _, _, cx| m.unsay(path.clone(), cx)))))
        });
        let small = |x: String, c: u32| div().text_size(s(t.size_small)).quiet(c).child(x);
        div().flex().flex_col().gap(s(4.0)).p(s(6.0)).rounded(s(t.r_band)).border_1().border_color(rgb(if edit.is_some() { t.accent } else { t.raised_edge }))
            .child(self.picture_head(("sheet", n), Some(x.path.clone()).filter(|_| !x.online), name_text(&x.name), error, cx))
            .child(div().flex().flex_wrap().gap(s(4.0)).children(cells))
            .children(ways.map(|w| div().flex().child(w)))
            .children(notes.into_iter().map(|n| small(n, t.faint)))
            .children(edit)
    }

    /// The name of a picture. A click on it tells what is in it.
    fn picture_head(&self, id: (&'static str, usize), file: Option<PathBuf>, name: Div, why: Option<String>, cx: &mut Context<Self>) -> Div {
        let t = th();
        let tones = file.as_ref().and_then(|p| self.asked_of.seen(p));
        let head = div().id(id).debug_selector(move || format!("{}-{}", id.0, id.1)).flex().items_start().gap(s(4.0)).px(s(2.0)).rounded(s(t.r_button)).text_size(s(t.size_small)).text_color(rgb(t.item))
            .child(div().flex_none().pt(s(4.0)).size(s(9.0)).children(file.is_some().then(|| icon(if tones.is_some() { "down" } else { "right" }, 9.0, t.dim))))
            .child(div().flex_1().min_w_0().child(name).children(why.map(|w| div().text_color(rgb(t.warn)).child(w))));
        let head = match file {
            Some(p) => head.cursor_pointer().group(LIT).hover(|x| x.bg(rgb(t.hover))).on_click(cx.listener(move |m, _, _, cx| m.ask(p.clone(), cx))),
            None => head,
        };
        div().flex().flex_col().gap(s(4.0)).child(head).children(tones.map(|w| div().pl(s(13.0)).pb(s(4.0)).text_size(s(t.size_small)).child(w)))
    }

    pub(super) fn materials(&self, window: &Window, cx: &mut Context<Self>) -> Div {
        let t = th();
        let wide = column_width(window);
        let all = div().flex().flex_col().gap(s(10.0));
        let small = |x: &str| div().text_size(s(t.size_small)).quiet(t.faint).child(x.to_string());
        let worn = self.info.as_ref().map(|i| self.sought.worn(i, &self.root(cx))).unwrap_or_default();
        let Some(w) = worn.get(self.mats.at) else { return all.child(small(words::NO_MATERIALS)) };
        let unsaid = self.unsaid();
        let name = |n: &str| if n.is_empty() { words::NO_NAME.to_string() } else { n.to_string() };
        let sign = || div().flex_none().text_color(rgb(t.warn)).child("⚠");
        let many = worn.len() > 1;
        // It opens in the panel itself and not over it: there is not always room below.
        let head = button("material", "").debug_selector(|| "material".into()).w_full().gap(s(6.0)).children((!unsaid.is_empty()).then(sign))
            .child(text(name(&w.name)).flex_1().min_w_0().font_weight(FontWeight::SEMIBOLD)).children(many.then(|| div().flex_none().quiet(t.dim).child(format!("{} / {}　▾", self.mats.at + 1, worn.len()))));
        let head = if many { head.on_click(cx.listener(|m, _, _, cx| { m.mats.listed = !m.mats.listed; cx.notify() })) } else { head };
        let list = (many && self.mats.listed).then(|| div().id("material-list").max_h(s(240.0)).overflow_y_scroll().py(s(2.0)).rounded(s(t.r_button)).bg(rgb(t.raised)).border_1().border_color(rgb(t.raised_edge)).children(worn.iter().enumerate().map(|(i, w)| {
            let base = w.picture.as_ref().map(|p| p.1.rsplit(['/', '\\']).next().unwrap_or(&p.1).to_string());
            choice(("material-at", i), "", i == self.mats.at).py(s(3.0)).debug_selector(move || format!("material-{i}"))
                .child(div().flex_1().min_w_0().flex().flex_col().child(text(name(&w.name))).children(base.map(|b| text(b).text_size(s(t.size_tiny)).quiet(t.faint)))).children(unsaid.contains(&i).then(sign))
                .on_click(cx.listener(move |m, _, _, cx| {
                    (m.mats.at, m.mats.listed, m.mats.menu) = (i, false, None);
                    cx.notify();
                }))
        })));
        let hint = (self.stage.paint != Paint::Materials || self.stage.look != Look::Lit).then(|| small(words::SEEN_IN_TEXTURES));
        let all = all.children(hint).child(div().flex().flex_col().gap(s(4.0)).child(head).children(list).children(w.place.as_ref().map(|p| path_text(p).text_size(s(t.size_small)).quiet(t.faint))));
        let chip = w.color.map(|c| div().flex().items_center().gap(s(6.0)).text_size(s(t.size_small)).child(div().size(s(12.0)).flex_none().rounded(s(2.0)).border_1().border_color(rgb(t.raised_edge)).bg(rgb(c))).child(format!("#{c:06x}")));
        let Some(kit) = self.kit_of(self.mats.at) else {
            let bare = w.picture.is_none() && chip.is_none();
            let picture = w.picture.clone().map(|(file, at, why)| self.picture_head(("sheet", 0), file, path_text(&at), why, cx));
            return all.children(picture).children(chip).when(bare, |d| d.child(small(words::NO_PICTURE)));
        };
        let said = self.mats.said(&self.item.rel);
        let (from, strays) = (kit.sources(&said), kit.strays(&said));
        let mut order: Vec<usize> = (0..kit.sheets.len()).filter(|n| !strays.contains(n)).collect();
        order.sort_by_key(|n| kit.sheets[*n].row.is_some());
        let frame = (!strays.is_empty()).then(|| div().debug_selector(|| "strays".into()).flex().flex_col().gap(s(6.0)).p(s(6.0)).rounded(s(t.r_band)).border_1().border_color(rgb(t.warn)).bg(rgba(t.warn << 8 | 0x14))
            .child(div().flex().gap(s(6.0)).text_size(s(t.size_small)).text_color(rgb(t.warn)).child(div().flex_none().child("⚠")).child(div().flex_1().min_w_0().child(words::STRAYS)))
            .children(strays.iter().map(|n| self.sheet(kit, *n, &said, &from, wide, cx))));
        all.child(div().flex().gap(s(6.0)).text_size(s(t.size_small)).child(div().flex_none().quiet(t.faint).child(words::FOLDER)).child(path_text(&format!("/{}", kit.folder)).flex_1().text_color(rgb(t.item))))
            .children(frame)
            // What was unknown stays at the top also once it is said: there it can be saved.
            .children(order.into_iter().map(|n| self.sheet(kit, n, &said, &from, wide, cx)))
    }

    /// A sign at the tab.
    pub(super) fn mats_dot(&self) -> Option<Div> {
        (!self.unsaid().is_empty()).then(|| dot().flex_none())
    }
}

/// Which pictures the materials show by themselves.
pub(super) fn bases(info: &Info, sought: &super::skins::Sought) -> Vec<Option<PathBuf>> {
    (0..info.slots.len()).map(|i| sought.base(info, i).and_then(|k| k.file().cloned())).collect()
}

#[cfg(test)]
mod tests {
    use super::*;
    use core::prelude::v1::test;

    fn sheet(name: &str, row: Option<EndRow>) -> Sheet {
        Sheet { path: name.into(), name: name.into(), key: 1, online: false, row, end: name[1..].into() }
    }

    #[test]
    fn what_the_viewer_is_told() {
        let t = Ends::default();
        let kit = |names: &[&str]| Kit { folder: String::new(), own: 0, sheets: names.iter().map(|n| sheet(n, t.row_of(&format!("{n}.png")).cloned())).collect() };
        let k = kit(&["a_BaseColor", "a_Normal", "a_Normal_GL", "a_ORM", "a_AO", "a_Odd"]);
        let number = |x: &Sheet| k.sheets.iter().position(|s| s.name == x.name).unwrap() + 10;
        let (f, cover) = k.fabric(&Said::new(), number);
        let ch = |file, channel, inverted| Some(Channel { file, channel, inverted });
        assert_eq!((f.normal, f.rough, f.metal, f.ao, f.opacity, f.glow, cover), (Some((11, false)), ch(13, 1, false), ch(13, 2, false), ch(14, 0, false), None, None, None));
        assert_eq!(k.strays(&Said::new()), [5]);
        // By hand: the unknown one shines, gloss is in place of roughness, and the colour is not one.
        let mut said = Said::new();
        for (n, c, h) in [(5, 0, Holds::Emissive), (0, 0, Holds::Nothing)] {
            let mut r = k.row(n, &said).unwrap_or_default();
            r.hold(c, h);
            said.insert(k.sheets[n].path.clone(), r);
        }
        let mut r = k.row(3, &said).unwrap();
        r.inverted[1] = true;
        said.insert(k.sheets[3].path.clone(), r);
        let (f, cover) = k.fabric(&said, number);
        assert_eq!((f.glow, f.rough, cover), (Some(15), ch(13, 1, true), Some(Cover::Color(PLAIN))));
        assert!(k.strays(&said).is_empty());
    }

    #[test]
    fn rules_that_fit() {
        let t = loom_catalog::first_table();
        let mut what = EndRow::default();
        what.hold(0, Holds::Roughness);
        assert!(fits(&t, "_Gloss", "a_Gloss_2k.png", &what) && fits(&t, "_gloss", "a_Gloss.png", &what));
        // Not its end, not a whole one, or one that a longer one comes before.
        assert!(!fits(&t, "_Glos", "a_Gloss.png", &what) && !fits(&t, "", "a_Gloss.png", &what) && !fits(&t, "_GL", "a_Normal_GL.png", &what));
    }

    /// `LOOM_MODELS`: a folder that is only read. Which models have more than a base color, as their files say it.
    #[test]
    #[ignore]
    fn real_models() {
        use loom_catalog::{Entry, Kind, Meta, ThumbState};
        let root = PathBuf::from(std::env::var("LOOM_MODELS").unwrap());
        fn walk(root: &std::path::Path, d: &std::path::Path, out: &mut Vec<Entry>) {
            for e in std::fs::read_dir(d).unwrap().flatten() {
                let p = e.path();
                if p.is_dir() {
                    walk(root, &p, out);
                } else if let Some(rel) = crate::pictures::inside(&p, root) {
                    let kind = Kind::of(&rel);
                    out.push(Entry { rel, kind, size: 1, mtime: 0, key: 0, thumb: ThumbState::None, meta: Meta::default(), added: 0, online: false });
                }
            }
        }
        let mut all = vec![];
        walk(&root, &root, &mut all);
        let t = Ends::default();
        let (mut models, mut with, mut slots, mut odd) = (0, 0, 0, 0);
        for e in all.iter().filter(|e| e.kind == Kind::Mesh) {
            let path = root.join(&e.rel);
            let Ok(m) = loom_media::model::load(&path) else { continue };
            models += 1;
            let mut said = vec![];
            for x in &m.materials {
                let Some(n) = x.base.map(|b| &m.textures[b as usize]) else { continue };
                let n = &loom_viewer::Texture { rel: n.rel.clone(), abs: n.abs.clone() };
                let name = crate::pictures::last(n).to_ascii_lowercase();
                let same: Vec<String> = all.iter().filter(|f| f.name().eq_ignore_ascii_case(&name)).map(|f| f.rel.clone()).collect();
                let crate::pictures::Found::Here(p) = crate::pictures::find(&root, &path, e.parent(), n, &same) else { continue };
                let Some(rel) = crate::pictures::inside(&p, &root) else { continue };
                let Some(own) = all.iter().find(|f| f.rel.eq_ignore_ascii_case(&rel)) else { continue };
                let folder: Vec<&Entry> = all.iter().filter(|f| f.parent() == own.parent()).collect();
                let kin = t.kin(&folder, folder.iter().position(|f| f.rel == own.rel).unwrap());
                slots += 1;
                odd += usize::from(!kin.strays.is_empty());
                if kin.parts.len() > 1 || !kin.strays.is_empty() {
                    said.push(format!("   {} {}: {}{}", x.name, own.name(), kin.parts.iter().map(|p| t.role(p.row)).collect::<Vec<_>>().join(", "), kin.strays.iter().map(|p| format!(" ?{}", folder[p.at].name())).collect::<String>()));
                }
            }
            if !said.is_empty() {
                with += 1;
                println!("{}\n{}", e.rel, said.join("\n"));
            }
        }
        println!("{models} models, {with} with more; {slots} materials with a picture, {odd} with unknown ones");
    }
}
