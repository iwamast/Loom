//! The tab with the materials of Unreal Engine: a list of what their base colour is, and choosing another one.
use super::context::On;
use super::details::head_of_details;
use super::frame::{button, choice, icon_button, text, tip};
use super::pane::GAP;
use super::setup::{plain, strong};
use super::*;
use crate::filter::Check;
use crate::ue::{self, Choice, Job, Listing, Material, State};
use loom_catalog::UeFilters;
use std::path::Path;
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::Instant;

const PAD: f32 = 8.0;
const SLIDER_W: f32 = 90.0;
/// Below the picture: the first line of the name.
const LABEL_H: f32 = 25.0;
const NAME_H: f32 = 17.0;
/// Choices often come one after another; the list for the other programs is made once they stop.
const REST: Duration = Duration::from_millis(600);

#[derive(Clone, Copy, PartialEq, Debug, Default)]
pub(super) enum Only {
    #[default]
    All,
    Is(State),
    Mixed,
}

const ONLY: [(Only, &str); 6] = [(Only::All, "すべて"), (Only::Is(State::Texture), "テクスチャ"), (Only::Is(State::Solid), "単色"), (Only::Is(State::Lost), "ファイルなし"), (Only::Is(State::None), "なし"), (Only::Mixed, "混ざっている")];

impl Only {
    fn takes(self, m: &Material) -> bool {
        match self {
            Only::All => true,
            Only::Is(s) => m.state() == s,
            Only::Mixed => m.mixed().is_some(),
        }
    }
}

struct Run {
    job: Job,
    since: Instant,
    stop: Arc<AtomicBool>,
}

pub(super) struct Materials {
    /// There is a tab for it, and that is in front.
    pub open: bool,
    pub front: bool,
    pub uproject: Option<PathBuf>,
    pub list: Option<Listing>,
    pub known: super::skins::Known,
    /// The list has been looked for, whether or not there is one.
    read: bool,
    /// Counts the readings; only the last one matters.
    asked: u64,
    /// Counts what the user chose.
    chosen: u64,
    error: Option<String>,
    /// Why the scripts gave up, and the log if Unreal wrote one.
    failed: Option<(Job, String, Option<PathBuf>)>,
    run: Option<Run>,
    next: Option<Job>,
    pub only: Only,
    folder: Option<String>,
    pub search: Entity<input::TextInput>,
    /// Places in the list of those that are shown, and how many there are of each kind.
    pub shown: Vec<usize>,
    counts: [usize; 6],
    pub at: Option<String>,
    scroll: UniformListScrollHandle,
    pub slider: Rc<Cell<Bounds<Pixels>>>,
    /// Folders to choose from, while one is being added to those of stand-ins.
    adding: Option<Vec<String>>,
    /// Pictures that were drawn, and whether they are large.
    pub asks: Vec<(String, bool)>,
    /// Own filters, for all projects; those that are on, which all have to agree; and how many each would show.
    pub mine: Store<UeFilters>,
    pub my: Vec<u64>,
    my_counts: HashMap<u64, usize>,
}

impl Materials {
    pub fn new(cx: &mut Context<Main>) -> Self {
        let search = cx.new(input::TextInput::new);
        cx.subscribe(&search, |m, _, _: &input::Changed, cx| {
            m.ue.scroll.0.borrow().base_handle.set_offset(Point::default());
            m.sift_materials(cx)
        }).detach();
        Self {
            open: false, front: false, uproject: None, list: None, known: Default::default(), read: false, asked: 0, chosen: 0, error: None, failed: None, run: None, next: None, only: Only::All, folder: None, search, shown: vec![], counts: [0; 6], at: None,
            scroll: UniformListScrollHandle::new(), slider: Rc::default(), adding: None, asks: vec![],
            mine: loom_catalog::config_dir().map_or_else(|_| Store::default(), |d| Store::load(&d).0), my: vec![], my_counts: HashMap::new(),
        }
    }

    /// Unreal is at work.
    pub fn taking(&self) -> bool {
        self.run.as_ref().is_some_and(|r| r.job == Job::Take)
    }

    fn accepts(c: &Check, m: &Material) -> bool {
        c.takes(&m.name, &m.path, m.now().and_then(|c| c.texture.as_deref()).map_or("", |t| t.rsplit('/').next().unwrap_or(t)))
    }

    pub fn count_my(&self, c: &Check) -> usize {
        self.list.iter().flat_map(|l| &l.materials).filter(|m| Self::accepts(c, m)).count()
    }

    fn current(&self) -> Option<&Material> {
        let at = self.at.as_ref()?;
        self.list.as_ref()?.materials.iter().find(|m| m.path == *at)
    }

    /// Another project, or another one of Unreal: nothing of it is left.
    fn empty(&mut self) {
        if let Some(r) = self.run.take() {
            r.stop.store(true, Ordering::Relaxed);
        }
        self.asked += 1;
        self.chosen += 1;
        (self.uproject, self.list, self.read, self.error, self.failed, self.next) = (None, None, false, None, None, None);
        (self.folder, self.at, self.adding, self.only) = (None, None, None, Only::All);
        (self.shown, self.counts) = (vec![], [0; 6]);
    }
}

fn clock(d: Duration) -> String {
    format!("{}:{:02}", d.as_secs() / 60, d.as_secs() % 60)
}

fn when(t: std::time::SystemTime) -> String {
    t.duration_since(std::time::UNIX_EPOCH).map_or(String::new(), |d| local_time((d.as_nanos() / 100) as i64))
}

/// All folders that lead to a material, with how many are below them.
fn folders(list: &[Material]) -> std::collections::BTreeMap<String, usize> {
    let mut all = std::collections::BTreeMap::new();
    for m in list {
        for (i, _) in m.path.match_indices('/').filter(|x| x.0 > 0) {
            *all.entry(m.path[..i].to_string()).or_default() += 1;
        }
    }
    all
}

/// Where there is no picture.
fn hatched() -> Div {
    let t = th();
    div().size_full().bg(rgb(t.thumb)).flex().items_center().justify_center().relative().child(div().absolute().size_full().bg(pattern_slash(rgb(t.preview), f32::from(s(5.0)), f32::from(s(5.0)))))
}

impl Main {
    pub(super) fn ue_front(&self) -> bool {
        self.ue.front
    }

    /// A tab is in front that shows no files.
    pub(super) fn files_hidden(&self) -> bool {
        self.setup_front() || self.ue_front()
    }

    pub(super) fn open_materials(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.open.is_none() {
            return;
        }
        self.close_quick(cx);
        self.close_finder(cx);
        (self.menu, self.context, self.arranging, self.form) = (Menu::None, None, false, None);
        self.leave_setup();
        (self.ue.open, self.ue.front) = (true, true);
        self.slides.turn();
        window.focus(&self.focus, cx);
        self.look_for_materials(cx);
        cx.notify();
    }

    /// What Unreal is doing goes on.
    pub(super) fn close_materials(&mut self, cx: &mut Context<Self>) {
        self.leaves(tabs::UE, usize::MAX - 1, "UE マテリアル".into(), self.ue_front());
        (self.ue.open, self.ue.front) = (false, false);
        cx.notify();
    }

    pub(super) fn forget_materials(&mut self) {
        self.ue.empty();
        (self.ue.open, self.ue.front) = (false, false);
    }

    /// The one that was chosen, or else the only one there is in the project.
    fn find_uproject(&self) -> Option<PathBuf> {
        let o = self.open.as_ref()?;
        if let Some(p) = &o.project.shared.ue_project {
            return Some(o.project.abs(p));
        }
        let mut all = self.entries.keys().filter(|r| r.to_ascii_lowercase().ends_with(".uproject"));
        all.next().filter(|_| all.next().is_none()).map(|r| o.project.abs(r))
    }

    /// Reads the list if there is news in it. Other programs may have made it anew.
    pub(super) fn look_for_materials(&mut self, cx: &mut Context<Self>) {
        let Some(p) = self.find_uproject() else {
            self.ue.read = self.loaded;
            if self.loaded {
                self.give_looks(cx);
            }
            return;
        };
        if self.ue.uproject.as_ref() != Some(&p) {
            self.ue.empty();
            self.ue.uproject = Some(p.clone());
        }
        self.ue.asked += 1;
        let (ticket, old) = (self.ue.asked, self.ue.list.as_ref().map(|l| l.stamp));
        let job = cx.background_executor().spawn(async move {
            let t = Instant::now();
            let r = (old != Some(ue::stamp(&p))).then(|| ue::read(&p));
            if r.is_some() {
                log(|| format!("materials read in {:.1} ms", t.elapsed().as_secs_f64() * 1e3));
            }
            r
        });
        cx.spawn(async move |this, cx| {
            let r = job.await;
            let _ = this.update(cx, |m, cx| {
                if m.ue.asked != ticket {
                    return;
                }
                m.ue.read = true;
                match r {
                    None => m.ue.error = None,
                    Some(Ok(l)) => (m.ue.list, m.ue.error) = (l, None),
                    // What was there before is still of use.
                    Some(Err(e)) => m.ue.error = Some(format!("{e:#}")),
                }
                // While it cannot be read, the pictures stay as they are.
                if m.ue.error.is_none() {
                    m.give_looks(cx);
                }
                m.sift_materials(cx);
            });
        })
        .detach();
    }

    /// Models show on their pictures what is chosen here.
    fn give_looks(&mut self, cx: &mut Context<Self>) {
        let list = self.ue.list.as_ref();
        self.ue.known = super::skins::Known { looks: list.map(Listing::looks).unwrap_or_default(), places: list.map(Listing::places).unwrap_or_default() };
        if let Some(o) = &self.open {
            o.engine.looks(self.ue.known.looks.clone());
        }
        self.sync_models(cx);
        self.find_quick(cx);
    }

    pub(super) fn sift_materials(&mut self, cx: &mut Context<Self>) {
        let any = ue::names(self.ue.search.read(cx).text());
        let x = &mut self.ue;
        let list = x.list.as_ref().map_or(&[][..], |l| &l.materials);
        if x.folder.as_ref().is_some_and(|f| !list.iter().any(|m| ue::within(&m.path, f))) {
            x.folder = None;
        }
        // The numbers say what a click on them would show.
        let seen: Vec<usize> = (0..list.len()).filter(|i| ue::matches(&list[*i].name, &any) && x.folder.as_ref().is_none_or(|f| ue::within(&list[*i].path, f))).collect();
        let checks: Vec<(u64, Check)> = x.mine.0.list.iter().filter_map(|f| Some((f.id, Check::new(f).ok()?))).collect();
        x.my.retain(|id| checks.iter().any(|c| c.0 == *id));
        let fits = |i: usize, but: Option<u64>| checks.iter().filter(|c| x.my.contains(&c.0) && Some(c.0) != but).all(|c| Materials::accepts(&c.1, &list[i]));
        x.my_counts = checks.iter().map(|(id, c)| (*id, seen.iter().filter(|i| x.only.takes(&list[**i]) && fits(**i, Some(*id)) && Materials::accepts(c, &list[**i])).count())).collect();
        let seen: Vec<usize> = seen.into_iter().filter(|i| fits(*i, None)).collect();
        x.counts = ONLY.map(|(o, _)| seen.iter().filter(|i| o.takes(&list[**i])).count());
        x.shown = seen.into_iter().filter(|i| x.only.takes(&list[*i])).collect();
        cx.notify();
    }

    fn only_materials(&mut self, only: Only, cx: &mut Context<Self>) {
        self.ue.only = only;
        self.ue.scroll.0.borrow().base_handle.set_offset(Point::default());
        self.sift_materials(cx);
    }

    fn toggle_ue_filter(&mut self, id: u64, cx: &mut Context<Self>) {
        let my = &mut self.ue.my;
        if my.contains(&id) { my.retain(|x| *x != id) } else { my.push(id) }
        self.ue.scroll.0.borrow().base_handle.set_offset(Point::default());
        self.sift_materials(cx);
    }

    fn all_materials(&mut self, cx: &mut Context<Self>) {
        (self.ue.only, self.ue.folder) = (Only::All, None);
        self.ue.my.clear();
        self.ue.search.update(cx, |i, cx| i.set_text("", cx));
        self.sift_materials(cx);
    }

    // ---- choosing ----

    /// Seen at once, and written. `None`: what the scripts take by themselves.
    pub(super) fn choose_base(&mut self, path: &str, n: Option<usize>, cx: &mut Context<Self>) {
        let x = &mut self.ue;
        let (Some(up), Some(m)) = (&x.uproject, x.list.as_mut().and_then(|l| l.materials.iter_mut().find(|m| m.path == path))) else { return };
        // The automatic one is no choice: it may be another one after the material was changed.
        let n = n.filter(|i| m.choices.get(*i).is_some_and(|c| !c.initial));
        if m.picked == n && !m.stale {
            return;
        }
        match ue::save_choice(up, path, n.map(|i| m.choices[i].key())) {
            Ok(()) => {
                (m.picked, m.stale) = (n, false);
                self.give_looks(cx);
                self.pass_on(cx);
            }
            Err(e) => self.error = Some(format!("保存できません: {e:#}")),
        }
        self.sift_materials(cx);
    }

    /// Has the list for Maya and Arkitekt made anew, in a moment.
    fn pass_on(&mut self, cx: &mut Context<Self>) {
        // A reading that is under way may have seen the settings of before.
        self.ue.asked += 1;
        self.ue.chosen += 1;
        let ticket = self.ue.chosen;
        cx.spawn(async move |this, cx| {
            cx.background_executor().timer(REST).await;
            let _ = this.update(cx, |m, cx| if m.ue.chosen == ticket { m.run_job(Job::Apply, cx) });
        })
        .detach();
    }

    // ---- taking them from Unreal ----

    pub(super) fn run_job(&mut self, job: Job, cx: &mut Context<Self>) {
        let Some(up) = self.ue.uproject.clone() else { return };
        if let Some(r) = &self.ue.run {
            match (job, r.job) {
                (Job::Take, Job::Take) => {}
                (Job::Take, Job::Apply) => {
                    r.stop.store(true, Ordering::Relaxed); // taking does that, too
                    self.ue.next = Some(Job::Take);
                }
                // What was chosen since it began may have come too late for it.
                (Job::Apply, _) => self.ue.next = self.ue.next.or(Some(Job::Apply)),
            }
            return;
        }
        let stop = Arc::new(AtomicBool::new(false));
        self.ue.run = Some(Run { job, since: Instant::now(), stop: stop.clone() });
        self.ue.failed = None;
        let (tx, rx) = futures::channel::oneshot::channel();
        let (hears, project) = (stop.clone(), up.clone());
        std::thread::spawn(move || drop(tx.send(ue::run(job, &project, &hears))));
        cx.spawn(async move |this, cx| {
            let Ok(r) = rx.await else { return };
            let _ = this.update(cx, |m, cx| m.taken_in(&stop, r, cx));
        })
        .detach();
        if job == Job::Take {
            // What was said of the one before would seem to be about this one.
            self.note = None;
            // The seconds go on.
            cx.spawn(async move |this, cx| loop {
                cx.background_executor().timer(Duration::from_millis(500)).await;
                let on = this.update(cx, |m, cx| {
                    cx.notify();
                    m.ue.taking()
                });
                if !on.unwrap_or(false) {
                    break;
                }
            })
            .detach();
        }
        cx.notify();
    }

    fn taken_in(&mut self, of: &Arc<AtomicBool>, r: anyhow::Result<Option<()>>, cx: &mut Context<Self>) {
        // One of a project that is not shown any more.
        let Some(run) = self.ue.run.take_if(|x| Arc::ptr_eq(&x.stop, of)) else { return };
        match r {
            Ok(Some(())) => {
                if run.job == Job::Take {
                    self.prefs.ue.took = Some(run.since.elapsed().as_secs_f32().round());
                    self.note = Some("UE マテリアルの取得が終わりました".into());
                }
                self.look_for_materials(cx);
            }
            Ok(None) if run.job == Job::Take => self.note = Some("取得を中止しました".into()),
            Ok(None) => {}
            Err(e) => {
                let e = format!("{e:#}");
                if !self.ue.front {
                    self.error = Some(format!("UE マテリアルを取得できませんでした: {e}"));
                }
                let log = self.ue.uproject.as_ref().filter(|_| run.job == Job::Take).and_then(|p| ue::log_since(p, run.since.elapsed()));
                self.ue.failed = Some((run.job, e, log));
            }
        }
        if let Some(job) = self.ue.next.take() {
            self.run_job(job, cx);
        }
        cx.notify();
    }

    fn stop_job(&mut self, cx: &mut Context<Self>) {
        if let Some(r) = &self.ue.run {
            r.stop.store(true, Ordering::Relaxed);
        }
        cx.notify();
    }

    // ---- where they come from ----

    fn pick_uproject(&mut self, cx: &mut Context<Self>) {
        let hwnd = self.hwnd;
        let Some(root) = self.open.as_ref().map(|o| o.project.root.clone()) else { return };
        let job = cx.background_executor().spawn(async move { win::pick_files(hwnd, "UE プロジェクトを選ぶ", Some(("Unreal Engine プロジェクト", "*.uproject"))) });
        cx.spawn(async move |this, cx| {
            let Some(p) = job.await.into_iter().next() else { return };
            let _ = this.update(cx, |m, cx| if m.open.as_ref().is_some_and(|o| o.project.root == root) { m.use_uproject(&p, cx) });
        })
        .detach();
    }

    pub(super) fn use_uproject(&mut self, p: &Path, cx: &mut Context<Self>) {
        let Some(o) = self.open.as_mut().filter(|_| !self.ue.taking()) else { return };
        if !p.extension().is_some_and(|e| e.eq_ignore_ascii_case("uproject")) {
            self.error = Some(".uproject のファイルを選んでください".into());
            return cx.notify();
        }
        match loom_catalog::save_ue_project(&o.project.root, Some(&o.project.rel(p))) {
            Ok(s) => {
                o.project.shared = s;
                self.look_for_materials(cx);
            }
            Err(e) => self.error = Some(format!("保存できません: {e:#}")),
        }
        cx.notify();
    }

    /// Opens the list of folders that can be added, or closes it.
    fn offer_placeholders(&mut self, cx: &mut Context<Self>) {
        let Some(p) = self.ue.uproject.clone().filter(|_| self.ue.adding.take().is_none()) else { return cx.notify() };
        let job = cx.background_executor().spawn(async move { ue::texture_folders(&p) });
        cx.spawn(async move |this, cx| {
            let r = job.await;
            let _ = this.update(cx, |m, cx| {
                match r {
                    Ok(v) => m.ue.adding = Some(v),
                    Err(e) => m.error = Some(format!("{e:#}")),
                }
                cx.notify();
            });
        })
        .detach();
    }

    pub(super) fn set_placeholder(&mut self, folder: &str, on: bool, cx: &mut Context<Self>) {
        let (Some(up), Some(l)) = (&self.ue.uproject, &mut self.ue.list) else { return };
        let mut v: Vec<String> = l.placeholders.iter().filter(|f| *f != folder).cloned().collect();
        if on {
            v.push(folder.into());
        }
        match ue::save_placeholders(up, &v) {
            Ok(()) => {
                (l.placeholders, self.ue.adding) = (v, None);
                self.pass_on(cx);
            }
            Err(e) => self.error = Some(format!("保存できません: {e:#}")),
        }
        cx.notify();
    }

    // ---- keys ----

    pub(super) fn search_materials(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.menu = Menu::None;
        self.ue.search.update(cx, |i, cx| {
            window.focus(&i.focus, cx);
            i.select_all(cx);
        });
    }

    pub(super) fn materials_key(&mut self, e: &KeyDownEvent, window: &mut Window, cx: &mut Context<Self>) {
        if self.composing(cx) {
            return;
        }
        let typing = self.ue.search.read(cx).focus.is_focused(window);
        let cols = self.material_grid(window).0 as isize;
        match e.keystroke.key.as_str() {
            "escape" if self.menu != Menu::None => (self.menu, self.ue.adding) = (Menu::None, None),
            "escape" if typing && !self.ue.search.read(cx).text().is_empty() => self.ue.search.update(cx, |i, cx| i.set_text("", cx)),
            "escape" | "enter" | "down" | "tab" if typing => {
                window.focus(&self.focus, cx);
                if self.ue.at.is_none() && e.keystroke.key != "escape" {
                    self.step_material(0, window);
                }
            }
            _ if typing => return,
            "escape" if self.form.is_some() => return self.close_form(window, cx),
            "escape" => self.ue.at = None,
            "left" => self.step_material(-1, window),
            "right" => self.step_material(1, window),
            "up" => self.step_material(-cols, window),
            "down" => self.step_material(cols, window),
            "home" => self.step_material(isize::MIN, window),
            "end" => self.step_material(isize::MAX, window),
            _ => return,
        }
        cx.stop_propagation();
        cx.notify();
    }

    fn step_material(&mut self, by: isize, window: &Window) {
        let (x, cols) = (&self.ue, self.material_grid(window).0);
        let Some(l) = &x.list else { return };
        let (at, last) = (x.shown.iter().position(|i| Some(&l.materials[*i].path) == x.at.as_ref()), x.shown.len() as isize - 1);
        let to = match (at, by) {
            (_, isize::MIN) => 0,
            (_, isize::MAX) => last,
            (Some(i), _) => i as isize + by,
            _ => 0,
        };
        if (0..=last).contains(&to) {
            x.scroll.scroll_to_item(to as usize / cols, ScrollStrategy::Nearest);
            self.ue.at = Some(l.materials[x.shown[to as usize]].path.clone());
        }
    }

    pub(super) fn size_materials(&mut self, to: f32, cx: &mut Context<Self>) {
        self.prefs.ue.tile_size = to.clamp(MIN_TILE, MAX_TILE).round();
        cx.notify();
    }

    fn material_tile(&self) -> f32 {
        let v = self.prefs.ue.tile_size;
        if v.is_finite() { v.clamp(MIN_TILE, MAX_TILE) } else { 108.0 }
    }

    // ---- drawing ----

    /// How a picture is called here. What the catalog leaves out, such as the folder that Unreal saves into, is
    /// looked at as if it were elsewhere.
    fn picture_of(&self, c: &Choice) -> Option<String> {
        let (o, f) = (self.open.as_ref()?, c.file.as_ref()?);
        let rel = o.project.rel(f);
        Some(if outside(&rel) || self.entries.contains_key(&rel) { rel } else { o.project.abs(&rel).to_string_lossy().replace('\\', "/") })
    }

    /// All that lie elsewhere, for the disk to be asked about them.
    pub(super) fn material_files(&self) -> Vec<String> {
        let list = self.ue.list.iter().filter(|_| self.ue.front).flat_map(|l| self.ue.shown.iter().map(|i| &l.materials[*i]));
        let own = self.ue.current().filter(|_| self.ue.front).into_iter().flat_map(|m| &m.choices);
        list.filter_map(Material::now).chain(own).filter_map(|c| self.picture_of(c)).collect()
    }

    /// What the base colour looks like, filling its place. `side` in pixels before the display's own scaling.
    fn sample(&mut self, c: Option<&Choice>, side: f32, scale: f32) -> AnyElement {
        let t = th();
        let small = side < f32::from(s(60.0));
        let Some(c) = c else { return hatched().when(!small, |d| d.child(div().relative().text_size(s(t.size_small)).quiet(t.dim).child("なし"))).into_any_element() };
        if let Some(v) = c.color.filter(|_| c.texture.is_none()) {
            // Its edge is drawn: some are as dark as what is behind them.
            return div().size_full().border_1().border_color(rgb(t.raised_edge)).bg(rgb(ue::screen(v))).into_any_element();
        }
        let rel = self.picture_of(c);
        let gone = rel.as_ref().is_none_or(|r| matches!(self.outside.seen(r), Some(crate::outside::Seen::Gone | crate::outside::Seen::Away)));
        if gone {
            return hatched().child(div().relative().text_size(s(t.size_small)).text_color(rgb(t.warn)).child(if small { "⚠" } else { "⚠ ファイルなし" })).into_any_element();
        }
        let rel = rel.unwrap();
        self.ue.asks.push((rel.clone(), side * scale > super::pane::SMALL));
        match self.entry(&rel).cloned() {
            Some(e) => self.picture(&e, side, scale),
            None => div().into_any_element(),
        }
    }

    pub(super) fn materials_search(&self, window: &Window, cx: &mut Context<Self>) -> Div {
        let t = th();
        let hint = self.set.keys.hint("マテリアルの名前を検索", "search-folder");
        self.ue.search.update(cx, |i, _| i.placeholder = hint.into());
        let i = self.ue.search.read(cx);
        let (on, some) = (i.focus.is_focused(window), !i.text().is_empty());
        let found = some.then(|| {
            div().flex_none().flex().items_center().gap(s(6.0)).text_size(s(t.size_small)).quiet(t.dim).child(format!("{} 件", self.ue.shown.len()))
                .child(icon_button("clear-materials", "close", "検索をやめる", false).on_click(cx.listener(|m, _, _, cx| m.ue.search.update(cx, |i, cx| i.set_text("", cx)))))
        });
        let field = div().id("materials-search").w_full().h(s(28.0)).pl(s(10.0)).pr(s(2.0)).occlude().flex().items_center().gap(s(8.0)).rounded(s(4.0)).bg(rgb(t.window)).border_1().border_color(rgb(if on { t.focus } else { t.raised_edge }))
            .text_size(s(t.size_list)).text_color(rgb(t.item)).child(icon("search", 14.0, t.faint)).child(div().flex_1().min_w_0().h_full().child(self.ue.search.clone())).children(found)
            .tooltip(tip("空白で区切ると、すべてを含むもの。カンマで区切ると、どれかに合うもの"));
        div().w_full().max_w(s(520.0)).child(field)
    }

    /// Tiles in a row, and their width.
    fn material_grid(&self, window: &Window) -> (usize, f32) {
        let w = self.pane_room(window) - 2.0 - 2.0 * PAD;
        let n = (((w + GAP) / (self.material_tile() + GAP)) as usize).max(1);
        (n, ((w - (n - 1) as f32 * GAP) / n as f32).floor())
    }

    fn material_rows(&mut self, rows: Range<usize>, window: &mut Window, cx: &mut Context<Self>) -> Vec<Div> {
        let t = th();
        let ((cols, w), scale) = (self.material_grid(window), window.scale_factor());
        let Some(l) = &self.ue.list else { return vec![] };
        let lines = Self::lines_of(self.ue.shown.iter().map(|i| l.materials[*i].name.as_str()), w, window);
        let (label_h, n) = (LABEL_H + (lines - 1) as f32 * NAME_H, self.ue.shown.len());
        let side = f32::from(s(w - 4.0));
        rows.map(|r| {
            let mut row = div().flex().h(s(w + label_h + GAP)).pl(s(PAD)).pt(s(GAP)).gap(s(GAP));
            for i in r * cols..((r + 1) * cols).min(n) {
                let Some(m) = self.ue.list.as_ref().and_then(|l| l.materials.get(self.ue.shown[i])).cloned() else { continue };
                let on = self.ue.at.as_ref() == Some(&m.path);
                let pic = self.sample(m.now(), side, scale);
                let badge = m.mixed().map(|n| {
                    div().absolute().top(s(5.0)).right(s(5.0)).h(s(16.0)).px(s(5.0)).flex().items_center().gap(s(3.0)).rounded(s(8.0)).bg(rgba(0x000000b8)).text_size(s(t.size_tiny)).text_color(rgb(0xf0f0f0))
                        .child(svg().path("layers").size(s(10.0)).flex_none().text_color(rgb(0xf0f0f0))).child(n.to_string())
                });
                let mark = m.stale.then(|| div().absolute().top(s(4.0)).left(s(6.0)).text_color(rgb(t.warn)).child("⚠"));
                let path = m.path.clone();
                row = row.child(
                    div().id(i).flex_none().w(s(w)).h(s(w + label_h)).relative().overflow_hidden().rounded(s(t.r_button)).border(s(2.0)).cursor_pointer()
                        .border_color(rgb(if on { t.accent } else { t.pane })).bg(rgb(if on { t.selected } else { t.pane }))
                        .when(!on, |d| d.group(LIT).hover(|x| x.bg(rgb(t.hover)).border_color(rgb(t.hover))))
                        .child(div().size(s(w - 4.0)).bg(rgb(t.thumb)).child(pic)).children(badge).children(mark)
                        .child(div().px(s(4.0)).pt(s(3.0)).child(div().whitespace_normal().text_ellipsis().line_clamp(lines).text_size(s(t.size_list)).font_weight(FontWeight::MEDIUM).text_color(rgb(t.item)).child(m.name.clone())))
                        .on_mouse_down(MouseButton::Left, cx.listener(move |m, _, w, cx| {
                            cx.stop_propagation();
                            w.focus(&m.focus, cx);
                            (m.ue.at, m.menu) = (Some(path.clone()), Menu::None);
                            cx.notify();
                        })),
                );
            }
            row
        })
        .collect()
    }

    /// The button, and what it is doing or has done.
    fn taking_view(&self, cx: &mut Context<Self>) -> Div {
        let t = th();
        let row = div().flex_1().min_w_0().flex().items_center().gap(s(8.0)).text_size(s(t.size_list));
        let say = |x: String, c: u32| text(x).min_w_0().quiet(c);
        if let Some(r) = self.ue.run.as_ref().filter(|r| r.job == Job::Take) {
            let (d, ending) = (r.since.elapsed(), r.stop.load(Ordering::Relaxed));
            let took = self.prefs.ue.took.filter(|v| v.is_finite() && *v >= 1.0);
            let before = took.map_or(String::new(), |v| format!("（前回 {}）", clock(Duration::from_secs_f32(v.min(86_400.0)))));
            // Never full before it is over.
            let bar = took.map(|v| (d.as_secs_f32() / v).min(0.95)).map(|v| div().flex_shrink(1.0).w(s(128.0)).min_w(s(30.0)).h(s(3.0)).rounded(px(2.0)).bg(rgb(t.raised_edge)).child(div().h_full().w(relative(v)).rounded(px(2.0)).bg(rgb(t.accent))));
            return row.child(plain("ue-stop", "中止").debug_selector(|| "ue-stop".into()).h(s(24.0)).when(ending, |d| d.opacity(0.4)).on_click(cx.listener(|m, _, _, cx| m.stop_job(cx))))
                .child(say(if ending { "中止しています…".into() } else { format!("取得中 {}{before}", clock(d)) }, t.text)).children(bar);
        }
        let row = row.children(self.ue.uproject.is_some().then(|| strong("ue-take", "UE から取得").debug_selector(|| "ue-take".into()).h(s(24.0)).px(s(8.0)).on_click(cx.listener(|m, _, _, cx| m.run_job(Job::Take, cx)))));
        if let Some((job, why, log)) = &self.ue.failed {
            let what = if *job == Job::Take { "取得できませんでした" } else { "選んだものは保存しましたが、Maya 用の一覧を更新できませんでした" };
            let show = log.clone().map(|file| button("ue-log", "ログを開く").debug_selector(|| "ue-log".into()).on_click(move |_, _, cx| cx.open_with_system(&file)));
            return row.child(div().id("ue-why").min_w_0().tooltip(tip(why.clone())).child(text(format!("⚠ {what}：{why}")).text_color(rgb(t.warn)))).children(show);
        }
        if let Some(e) = self.ue.error.as_ref().filter(|_| self.ue.list.is_some()).or(self.ue.list.as_ref().and_then(|l| l.trouble.as_ref())) {
            return row.child(div().id("ue-why").min_w_0().tooltip(tip(e.clone())).child(text(format!("⚠ {e}")).text_color(rgb(t.warn))));
        }
        row.children(self.ue.list.as_ref().and_then(|l| l.taken).map(|x| say(format!("最後に取得 {}", when(x)), t.dim)))
    }

    fn folder_button(&self, cx: &mut Context<Self>) -> Div {
        let t = th();
        let name = self.ue.folder.as_ref().map_or("すべてのフォルダ".to_string(), |f| f.rsplit('/').next().unwrap_or(f).into());
        let full = self.ue.folder.clone().unwrap_or("UE のフォルダで絞り込む（下の階層も含む）".into());
        let list = self.popup(self.menu == Menu::UeFolders, true, 320.0, |cx| {
            let l = self.ue.list.as_ref().map_or(&[][..], |l| &l.materials);
            let pick = |to: Option<String>| cx.listener(move |m: &mut Main, _: &ClickEvent, _, cx| {
                (m.ue.folder, m.menu) = (to.clone(), Menu::None);
                m.ue.scroll.0.borrow().base_handle.set_offset(Point::default());
                m.sift_materials(cx);
            });
            let all = choice("ue-all", "すべてのフォルダ", self.ue.folder.is_none()).on_click(pick(None)).into_any_element();
            let rows = folders(l).into_iter().enumerate().map(|(i, (f, n))| {
                let deep = f.matches('/').count() - 1;
                choice(("ue-folder", i), f.rsplit('/').next().unwrap_or(&f).to_string(), self.ue.folder.as_ref() == Some(&f)).pl(s(8.0 + 12.0 * deep as f32))
                    .child(div().flex_1()).child(div().flex_none().text_size(s(t.size_small)).quiet(t.faint).child(n.to_string())).on_click(pick(Some(f))).into_any_element()
            }).collect::<Vec<_>>();
            [all].into_iter().chain(rows).collect()
        }, cx);
        div().relative().flex_none().child(button("ue-folders", "").debug_selector(|| "ue-folders".into()).w(s(140.0)).tooltip(tip(full)).child(text(name).flex_1().min_w_0()).child(div().flex_none().quiet(t.dim).child("▾")).on_click(cx.listener(|m, _, _, cx| m.toggle_menu(Menu::UeFolders, cx)))).children(list)
    }

    fn source_button(&self, cx: &mut Context<Self>) -> Div {
        let t = th();
        let list = self.popup(self.menu == Menu::UeSource, true, 340.0, |cx| {
            let head = |x: &'static str| div().flex_1().text_size(s(t.size_small)).font_weight(FontWeight::BOLD).text_color(rgb(t.heading)).child(x);
            let field = |x: String| div().flex_1().min_w_0().h(s(24.0)).px(s(8.0)).flex().items_center().rounded(s(t.r_button)).bg(rgb(t.field)).text_size(s(t.size_list)).child(text(x).min_w_0());
            let now = self.ue.uproject.as_ref().zip(self.open.as_ref()).map_or("まだ選んでいません".to_string(), |(p, o)| o.project.rel(p));
            let busy = self.ue.taking();
            let rows = self.ue.list.iter().flat_map(|l| &l.placeholders).enumerate().map(|(i, f)| {
                let f2 = f.clone();
                field(f.clone()).flex_none().pr(px(0.0)).child(div().flex_1()).child(icon_button(("ue-no-stand-in", i), "close", "外す", false).on_click(cx.listener(move |m, _, _, cx| m.set_placeholder(&f2, false, cx))))
            }).collect::<Vec<_>>();
            let some = !rows.is_empty();
            let known = self.ue.list.as_ref().map_or(&[][..], |l| &l.placeholders);
            let offers = self.ue.adding.as_ref().map(|v| {
                let v: Vec<_> = v.iter().filter(|f| !known.contains(f)).collect();
                div().id("ue-offers").max_h(s(190.0)).overflow_y_scroll().rounded(s(t.r_button)).border_1().border_color(rgb(t.raised_edge)).bg(rgb(t.popup))
                    .when(v.is_empty(), |d| d.p(s(8.0)).quiet(t.dim).child("追加できるフォルダがありません"))
                    .children(v.into_iter().enumerate().map(|(i, f)| {
                        let to = f.clone();
                        choice(("ue-offer", i), f.clone(), false).on_click(cx.listener(move |m, _, _, cx| m.set_placeholder(&to, true, cx)))
                    }))
            });
            vec![div().px(s(12.0)).py(s(8.0)).flex().flex_col().gap(s(6.0))
                .child(div().h(s(24.0)).flex().items_center().child(head("UE プロジェクト")))
                .child(div().flex().gap(s(6.0)).child(field(now)).child(button("ue-pick", "選ぶ…").when(busy, |d| d.opacity(0.4)).on_click(cx.listener(|m, _, _, cx| if !m.ue.taking() { m.pick_uproject(cx) }))))
                .child(div().mt(s(4.0)).h(s(24.0)).flex().items_center().child(head("仮テクスチャのフォルダ"))
                    .child(self.help_in("stand-in-help", "仮テクスチャのフォルダ", &["まだ本物がないところに入れておく、仮のテクスチャのフォルダです。この中のテクスチャは、BaseColor に使いません。"], 280.0, true, cx))
                    .child(icon_button("ue-add-stand-in", "plus", "フォルダを追加", self.ue.adding.is_some()).when(self.ue.list.is_none(), |d| d.opacity(0.4)).on_click(cx.listener(|m, _, _, cx| if m.ue.list.is_some() { m.offer_placeholders(cx) }))))
                .children(rows).when(!some, |d| d.child(div().text_size(s(t.size_list)).quiet(t.faint).child("なし"))).children(offers).into_any_element()]
        }, cx);
        div().relative().flex_none().child(icon_button("ue-source", "sliders", "取得の設定", self.menu == Menu::UeSource).debug_selector(|| "ue-source".into()).on_click(cx.listener(|m, _, _, cx| {
            m.ue.adding = None;
            m.toggle_menu(Menu::UeSource, cx)
        }))).children(list)
    }

    fn only_row(&self, window: &Window, cx: &mut Context<Self>) -> Div {
        let t = th();
        // The line between them is only drawn where all are in one row: otherwise it ends a row, or begins one.
        let wide = |x: &str, size: f32| {
            let run = TextRun { len: x.len(), font: t.font.clone(), color: rgb(0).into(), background_color: None, underline: None, strikethrough: None };
            f32::from(window.text_system().shape_line(x.to_string().into(), s(size), &[run], None).width) / t.scale
        };
        let all: f32 = ONLY.iter().zip(self.ue.counts).map(|((_, name), n)| wide(name, t.size_list) + wide(&n.to_string(), t.size_small) + 18.0 + 5.0 + 5.0).sum();
        let one_row = all + 14.0 + 16.0 <= self.pane_room(window);
        let chips = ONLY.into_iter().zip(self.ue.counts).enumerate().flat_map(|(i, ((o, name), n))| {
            let on = self.ue.only == o;
            let bar = (o == Only::Mixed && one_row).then(|| div().flex_none().mx(s(4.0)).w(px(1.0)).h(s(14.0)).bg(rgb(t.raised_edge)).into_any_element());
            let chip = div().id(("ue-only", i)).debug_selector(move || format!("ue-only-{i}")).flex_none().h(s(22.0)).px(s(9.0)).flex().items_center().gap(s(5.0)).rounded(s(11.0)).cursor_pointer().bg(rgb(if on { t.selected } else { t.pill })).text_color(rgb(if on { t.strong } else { t.text }))
                .when(!on, |d| d.group(LIT).hover(|x| x.bg(rgb(t.hover)))).child(name).child(div().text_size(s(t.size_small)).quiet(if on { t.dim_on } else { t.faint }).child(n.to_string()))
                .when(o == Only::Mixed, |d| d.tooltip(tip("テクスチャが 2 枚以上、または色が 2 つ以上混ざっているマテリアル")))
                .on_click(cx.listener(move |m, _, _, cx| m.only_materials(o, cx)));
            bar.into_iter().chain([chip.into_any_element()])
        }).collect::<Vec<_>>();
        div().flex_none().px(s(6.0)).pb(s(6.0)).flex().flex_wrap().items_center().gap(s(5.0)).text_size(s(t.size_list)).children(chips).children(self.own_chips(cx))
    }

    /// As in the row of filters of a folder.
    fn own_chips(&self, cx: &mut Context<Self>) -> Vec<AnyElement> {
        let t = th();
        let mine = self.ue.mine.0.list.iter().map(|f| {
            let (id, on, n) = (f.id, self.ue.my.contains(&f.id), self.ue.my_counts.get(&f.id).copied().unwrap_or(0));
            div().id(("ue-mine", id as usize)).debug_selector(move || format!("ue-mine-{id}")).flex_none().max_w(s(200.0)).h(s(22.0)).px(s(9.0)).flex().items_center().gap(s(6.0)).rounded(s(11.0)).cursor_pointer().bg(rgb(if on { t.selected } else { t.pill })).text_color(rgb(if on { t.strong } else { t.text }))
                .when(!on, |d| d.group(LIT).hover(|x| x.bg(rgb(t.hover))))
                .child(div().flex_none().size(s(8.0)).rounded(s(4.0)).bg(rgb(f.color))).child(text(f.name.clone()).min_w_0()).child(div().flex_none().text_size(s(t.size_small)).quiet(if on { t.dim_on } else { t.faint }).child(n.to_string()))
                .tooltip(tip("右クリックで編集・複製・並べ替え・削除"))
                .on_click(cx.listener(move |m, _, _, cx| m.toggle_ue_filter(id, cx)))
                .on_mouse_down(MouseButton::Right, cx.listener(move |m, e: &MouseDownEvent, w, cx| {
                    cx.stop_propagation();
                    m.open_context(On::UeChip, vec![id.to_string()], e.position, w, cx)
                })).into_any_element()
        });
        let make = div().id("ue-make").debug_selector(|| "ue-make".into()).flex_none().h(s(22.0)).px(s(9.0)).flex().items_center().rounded(s(11.0)).border_1().border_dashed().border_color(rgb(t.popup_edge)).quiet(t.dim).cursor_pointer().group(LIT).hover(|x| x.bg(rgb(t.raised)).text_color(rgb(t.dim_on)))
            .tooltip(tip("条件を組み合わせて、自分のフィルタを作る")).child("＋ 作成").on_click(cx.listener(|m, _, w, cx| m.open_form(0, true, w, cx)));
        mine.chain([make.into_any_element()]).collect()
    }

    pub(super) fn materials_view(&mut self, window: &mut Window, cx: &mut Context<Self>) -> Div {
        let t = th();
        let x = &self.ue;
        let blank = |d: Div| div().flex_1().min_h_0().flex().flex_col().items_center().justify_center().gap(s(12.0)).p(s(16.0)).text_center().quiet(t.dim).child(d);
        let body = if x.uproject.is_none() && x.read {
            blank(div().child("UE プロジェクト（.uproject）を選んでください")).child(strong("ue-first", "選ぶ…").on_click(cx.listener(|m, _, _, cx| m.pick_uproject(cx))))
        } else if x.list.is_none() {
            match &x.error {
                Some(e) => blank(div().text_color(rgb(t.warn)).child(e.clone())),
                None if !x.read => blank(div().child("読み込み中…")),
                None if x.taking() => blank(div().child("UE から取得しています。終わると、ここに一覧が出ます")),
                None => blank(div().child("「UE から取得」を押すと、マテリアルの一覧ができます。UE は裏で動くので、開く必要はありません")),
            }
        } else if x.shown.is_empty() {
            let narrowed = x.only != Only::All || !x.my.is_empty() || x.folder.is_some() || !x.search.read(cx).text().is_empty();
            blank(div().child(if narrowed { "条件に合うマテリアルがありません" } else { "マテリアルがありません" })).children(narrowed.then(|| button("ue-clear", "条件を解除").on_click(cx.listener(|m, _, _, cx| m.all_materials(cx)))))
        } else {
            let rows = x.shown.len().div_ceil(self.material_grid(window).0);
            div().flex_1().min_h_0().child(uniform_list("materials", rows, cx.processor(|m, r, w, cx| m.material_rows(r, w, cx))).track_scroll(&x.scroll).size_full())
        };
        let top = div().flex_none().p(s(6.0)).flex().items_center().gap(s(8.0)).child(self.taking_view(cx)).children(self.ue.list.is_some().then(|| self.folder_button(cx))).child(self.source_button(cx));
        let track = self.ue.slider.clone();
        let at = (self.material_tile() - MIN_TILE) / (MAX_TILE - MIN_TILE) * (SLIDER_W - 10.0);
        let slider = div().id("ue-slider").w(s(SLIDER_W)).h(s(24.0)).flex_none().relative().cursor_pointer()
            .child(canvas(move |b, _, _| track.set(b), |_, _, _, _| {}).absolute().size_full())
            .child(div().absolute().top(s(11.0)).w_full().h(s(3.0)).rounded(px(2.0)).bg(rgb(t.raised_edge)))
            .child(div().absolute().top(s(11.0)).w(s(at + 5.0)).h(s(3.0)).rounded(px(2.0)).bg(rgb(t.accent)))
            .child(div().absolute().top(s(7.0)).left(s(at)).size(s(10.0)).rounded(s(5.0)).bg(rgb(t.accent)))
            .on_mouse_down(MouseButton::Left, cx.listener(|m, e: &MouseDownEvent, _, cx| {
                m.drag = Some(Drag::Slider);
                m.slide(e.position.x, cx);
            }));
        let low = div().flex_none().h(s(30.0)).px(s(10.0)).flex().items_center().gap(s(6.0)).bg(rgb(t.band)).border_t_1().border_color(rgb(t.edge)).text_size(s(t.size_small)).quiet(t.faint)
            .child(text(format!("{} 個", self.ue.shown.len())).flex_1().min_w_0()).child(icon("small", 10.0, t.dim)).child(slider).child(icon("large", 15.0, t.dim));
        div().flex_1().min_h_0().w_full().flex().flex_col().bg(rgb(t.pane)).border_1().border_color(rgb(t.pane_edge)).rounded(s(t.r_pane)).overflow_hidden()
            .on_mouse_down(MouseButton::Left, cx.listener(|m, _, w, cx| {
                w.focus(&m.focus, cx);
                cx.notify();
            }))
            .child(top).children(self.ue.list.is_some().then(|| self.only_row(window, cx)))
            .child(div().relative().flex_1().min_h_0().flex().flex_col().child(body).children(self.form_panel(0, 430.0, window, cx))).children(self.ue.list.is_some().then_some(low))
    }

    pub(super) fn material_details(&mut self, width: f32, window: &Window, cx: &mut Context<Self>) -> Stateful<Div> {
        let t = th();
        let panel = head_of_details(width, cx);
        let Some(m) = self.ue.current().cloned() else {
            return panel.child(div().flex_1().flex().items_center().justify_center().p(s(24.0)).text_size(s(t.size)).quiet(t.faint).child("マテリアルを選んでください"));
        };
        let (scale, height) = (window.scale_factor(), (width - 2.0) * 0.75);
        let pic = self.sample(m.now(), f32::from(s(height)), scale);
        // A colour fills it, a picture keeps its shape.
        let flat = m.now().is_none_or(|c| c.texture.is_none() || c.file.is_none());
        let fact = |k: &'static str, v: &str| {
            let v = v.to_string();
            div().id(k).flex().gap(s(8.0)).tooltip(tip(v.clone())).child(div().w(s(60.0)).flex_none().quiet(t.faint).child(k)).child(div().flex_1().min_w_0().overflow_hidden().whitespace_nowrap().text_ellipsis_start().text_color(rgb(t.item)).child(v))
        };
        // Those that only one channel is used of are left out, unless it is what is shown.
        let now = m.picked.or(m.choices.iter().position(|c| c.initial));
        let mut rows: Vec<(Option<usize>, Choice)> = m.choices.iter().enumerate().filter(|(i, c)| !c.mask || now == Some(*i) || c.initial).map(|(i, c)| (Some(i), c.clone())).collect();
        if let Some(o) = &m.other {
            rows.insert(0, (None, o.clone()));
        }
        let many = rows.len() > 1;
        let mut list = vec![];
        for (n, (i, c)) in rows.into_iter().enumerate() {
            let on = many && i == now;
            let auto = many && (c.initial || i.is_none());
            let small = f32::from(s(28.0));
            let pic = self.sample(Some(&c), small, scale);
            let lost = c.texture.is_some() && c.file.is_none();
            let about = match (&c.parameter, lost) {
                (_, true) => "画像がこの PC にありません。次の取得で表示します".to_string(),
                (Some(p), _) => p.clone(),
                (None, _) if c.texture.is_some() && i.is_some() => "パラメータではないテクスチャ".into(),
                _ => String::new(),
            };
            let ring = div().flex_none().size(s(12.0)).rounded(s(6.0)).border_1().border_color(rgb(if on { t.strong } else { t.dim })).flex().items_center().justify_center().when(on, |d| d.child(div().size(s(6.0)).rounded(s(3.0)).bg(rgb(t.strong))));
            let path = m.path.clone();
            list.push(div().id(("ue-base", n)).debug_selector(move || format!("ue-base-{n}")).min_h(s(36.0)).px(s(6.0)).py(s(4.0)).flex().items_center().gap(s(8.0)).rounded(s(t.r_button))
                .when(on, |d| d.bg(rgb(t.selected))).when(many, |d| d.cursor_pointer().child(ring)).when(many && !on, |d| d.group(LIT).hover(|x| x.bg(rgb(t.hover))))
                .child(div().flex_none().size(s(28.0)).rounded(px(2.0)).overflow_hidden().child(pic))
                .child(div().flex_1().min_w_0().child(text(c.name()).text_color(rgb(if on { t.strong } else { t.item }))).children((!about.is_empty()).then(|| div().whitespace_normal().text_size(s(t.size_small)).map(|d| if lost { d.text_color(rgb(t.warn)) } else { d.quiet(if on { t.dim_on } else { t.dim }) }).child(about))))
                .when(auto, |d| d.child(div().flex_none().text_size(s(t.size_small)).quiet(if on { t.dim_on } else { t.dim }).child("自動")))
                .when(many, |d| d.on_click(cx.listener(move |m, _, _, cx| m.choose_base(&path, i, cx)))));
        }
        let none = list.is_empty();
        let path = m.path.clone();
        let back = (m.picked.is_some() || m.stale).then(|| div().id("ue-auto").debug_selector(|| "ue-auto".into()).flex_none().px(s(6.0)).rounded(s(t.r_button)).cursor_pointer().text_size(s(t.size_small)).text_color(rgb(t.item)).hover(|x| x.bg(rgb(t.hover))).child("自動に戻す").on_click(cx.listener(move |m, _, _, cx| m.choose_base(&path, None, cx))));
        panel
            .child(div().flex_none().mt(s(6.0)).w_full().h(s(height)).bg(rgb(t.preview)).flex().justify_center().child(div().h_full().when(flat, |d| d.w_full()).when(!flat, |d| d.w(s(height))).child(pic)))
            .child(div().flex_none().px(s(12.0)).pt(s(10.0)).flex().flex_col().gap(s(6.0))
                .child(div().text_size(s(14.0)).font_weight(FontWeight::SEMIBOLD).text_color(rgb(t.strong)).child(m.name.clone()))
                .child(fact("親", if m.parent == m.path { "なし（親マテリアル）" } else { &m.parent })).child(fact("フォルダ", m.folder())))
            .child(div().flex_none().px(s(12.0)).pt(s(14.0)).pb(s(4.0)).h(s(38.0)).flex().items_center().justify_between().child(div().font_weight(FontWeight::SEMIBOLD).text_color(rgb(t.heading)).child("BaseColor")).children(back))
            .children(m.stale.then(|| div().flex_none().px(s(12.0)).pb(s(6.0)).text_size(s(t.size_small)).text_color(rgb(t.warn)).child("⚠ 選んであったものが使われなくなったので、自動で選んでいます")))
            .child(div().flex_none().px(s(6.0)).pb(s(12.0)).flex().flex_col().gap(s(2.0)).children(list).when(none, |d| d.child(div().px(s(6.0)).quiet(t.faint).child("なし"))))
    }
}
