//! Projects that were renamed or moved: they are followed, or the user is asked. What is copied where is in the catalog.
use super::dialog::{Dialog, main_button};
use super::frame::{button, text, tip};
use super::setup::{say, way};
use super::*;
use loom_catalog::{Arrival, Choice, Handed, Heir, arrive, heirs, moved_to, note, weigh};
use std::path::Path;

impl Main {
    pub(super) fn open_project(&mut self, root: PathBuf, window: &mut Window, cx: &mut Context<Self>) {
        self.open_as(root, Choice::Look, window, cx);
    }

    pub(super) fn open_as(&mut self, root: PathBuf, choice: Choice, window: &mut Window, cx: &mut Context<Self>) {
        self.menu = Menu::None;
        let why = if self.busy() {
            Some("ファイルの処理が終わってから切り替えてください")
        } else if self.ue.taking() {
            Some("UE マテリアルの取得が終わるか、中止してから切り替えてください")
        } else if self.packing.get() {
            Some(words::PACK_FIRST_SWITCH)
        } else {
            None
        };
        if let Some(why) = why {
            self.note = Some(why.into());
            return cx.notify();
        }
        // What belongs to it is about to be exchanged.
        let again = matches!(choice, Choice::From(_)) && self.is_open(&root);
        if again {
            self.leave_project(window, cx);
        }
        self.opening += 1;
        let ticket = self.opening;
        self.projects.opens = Some(root.clone());
        let (from, listed) = (if let Choice::From(f) = &choice { Some(f.clone()) } else { None }, self.recent.roots.clone());
        // Off the UI thread: a sleeping disk or dead network path can take seconds.
        let at = root.clone();
        let job = cx.background_executor().spawn(async move {
            arrive(&at, choice, &listed).map(|a| match a {
                Arrival::Open { project, was, handed } => {
                    let old = handed.as_ref().map(|h| h.from.clone()).or(was).or(from).filter(|o| *o != project.root);
                    // One that is still there, as on a drive that is plugged in again, stays in the list.
                    let gone = old.as_ref().is_some_and(|o| !o.is_dir());
                    Ok((project, old, gone, handed))
                }
                a => Err(a),
            })
        });
        cx.spawn_in(window, async move |this, cx| {
            let r = job.await;
            let _ = this.update_in(cx, |m, window, cx| {
                if m.opening != ticket {
                    return;
                }
                m.projects.opens = None;
                cx.notify();
                match r {
                    Ok(Ok((project, old, gone, handed))) => m.landed(*project, old, gone, handed, window, cx),
                    Ok(Err(Arrival::Ask { root, heir })) => m.show_dialog(Dialog::Heir { root, heir, asked: true }, window, cx),
                    Ok(Err(_)) => {
                        m.look_for_projects(cx);
                        if m.open.is_some() { m.show_dialog(Dialog::Stray { root }, window, cx) } else { m.projects.lost = Some(root) }
                    }
                    Err(e) => {
                        let e = format!("{e:#}");
                        if again {
                            // As it was, and the message is still there then.
                            m.boot = Some(e);
                            return m.open_project(root, window, cx);
                        }
                        m.error = Some(e);
                        m.look_for_projects(cx);
                    }
                }
            });
        })
        .detach();
    }

    fn landed(&mut self, project: Project, old: Option<PathBuf>, gone: bool, handed: Option<Handed>, window: &mut Window, cx: &mut Context<Self>) {
        let (root, p) = (project.root.clone(), project.clone());
        self.projects.lost = None;
        self.switch_to(project, window, cx);
        cx.background_executor().spawn(async move {
            if let Err(e) = note(&p) {
                log(|| format!("place not noted: {e:#}"));
            }
        })
        .detach();
        let Some(old) = old else { return };
        if gone && let Err(e) = self.recent.push_from(&root, Some(&old)) {
            self.error = Some(format!("履歴を保存できません: {e:#}"));
        }
        self.note = Some(match handed {
            Some(Handed { aside: Some(a), .. }) => listing::fill(words::MOVED_ASIDE, &[&old.display(), &a.display()]),
            Some(_) => listing::fill(words::MOVED_TAKEN, &[&old.display()]),
            None => listing::fill(words::MOVED_FOLLOWED, &[&root.display()]),
        });
        self.look_for_projects(cx);
    }

    /// The folder of the open project cannot be read: perhaps it has another name by now. Asked again every few seconds.
    pub(super) fn follow_project(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        // All of these hold on to paths that are about to change, or to an answer that is not given yet.
        let held = |m: &Self| m.held().is_some() || m.moving || m.projects.opens.is_some() || !m.dialogs.is_empty();
        let Some(root) = self.open.as_ref().map(|o| o.project.root.clone()).filter(|_| !held(self) && !self.projects.following) else { return };
        self.projects.following = true;
        let at = root.clone();
        let job = cx.background_executor().spawn(async move { moved_to(&at) });
        cx.spawn_in(window, async move |this, cx| {
            let to = job.await;
            let _ = this.update_in(cx, |m, window, cx| {
                m.projects.following = false;
                if to.is_some() && m.is_open(&root) && !held(m) {
                    // First of all, so that nothing holds the cache any more.
                    m.leave_project(window, cx);
                    m.open_project(root, window, cx);
                }
            });
        })
        .detach();
    }

    /// The user shows where a project went.
    pub(super) fn pick_moved(&mut self, old: PathBuf, window: &mut Window, cx: &mut Context<Self>) {
        let hwnd = self.hwnd;
        let job = cx.background_executor().spawn(async move {
            let near = old.ancestors().skip(1).find(|p| p.is_dir()).map_or(PathBuf::new(), Path::to_path_buf);
            let to = crate::win::pick_folder(hwnd, words::MOVED_PICK, &near)?;
            Some((weigh(&to, &old), to, old))
        });
        cx.spawn_in(window, async move |this, cx| {
            if let Some((heir, to, old)) = job.await {
                let _ = this.update_in(cx, |m, w, cx| m.picked_moved(heir, to, old, w, cx));
            }
        })
        .detach();
    }

    pub(super) fn picked_moved(&mut self, heir: Option<Heir>, to: PathBuf, old: PathBuf, window: &mut Window, cx: &mut Context<Self>) {
        match heir {
            // Not without a question if it looks like the wrong folder, or has something of its own.
            Some(heir) if heir.replaces || heir.found * 2 < heir.marked => self.show_dialog(Dialog::Heir { root: to, heir, asked: false }, window, cx),
            _ => self.open_as(to, Choice::From(old), window, cx),
        }
    }

    /// Everything that the open project could take over, to choose from.
    pub(super) fn show_heirs(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(root) = self.open.as_ref().map(|o| o.project.root.clone()) else { return };
        let listed = self.recent.roots.clone();
        let at = root.clone();
        let job = cx.background_executor().spawn(async move { heirs(&at, &listed) });
        cx.spawn_in(window, async move |this, cx| {
            let list = job.await;
            let _ = this.update_in(cx, |m, window, cx| {
                if !m.is_open(&root) {
                } else if list.is_empty() {
                    m.note = Some(words::MOVED_NONE.into());
                    cx.notify();
                } else {
                    m.show_dialog(Dialog::Heirs { root, list }, window, cx);
                }
            });
        })
        .detach();
    }

    pub(super) fn answer_heir(&mut self, take: bool, window: &mut Window, cx: &mut Context<Self>) {
        let Some(Dialog::Heir { root, heir, .. }) = self.dialogs.front() else { return };
        let (root, from) = (root.clone(), heir.from.clone());
        self.close_dialog(window, cx);
        self.open_as(root, if take { Choice::From(from) } else { Choice::Fresh }, window, cx);
    }

    pub(super) fn heir_body(&self, root: &Path, heir: &Heir, asked: bool, cx: &mut Context<Self>) -> Div {
        let t = th();
        let line = |a: &'static str, p: &Path| div().flex().items_center().gap(s(8.0)).child(div().w(s(80.0)).flex_none().quiet(t.dim).child(a)).child(div().id(a).flex_1().min_w_0().child(text(p.display().to_string())).tooltip(tip(p.display().to_string())));
        let few = heir.marked > 0 && heir.found * 2 < heir.marked;
        let count = if heir.marked == 0 { words::MOVED_NO_TAGS.to_string() } else { listing::fill(words::MOVED_COUNT, &[&heir.marked, &heir.found]) };
        let no = if asked {
            button("heir-fresh", words::MOVED_FRESH).on_click(cx.listener(|m, _, w, cx| m.answer_heir(false, w, cx)))
        } else {
            button("heir-stop", words::CANCEL).on_click(cx.listener(|m, _, w, cx| m.close_dialog(w, cx)))
        };
        div().flex().flex_col().child(if asked { words::MOVED_SAME } else { words::MOVED_TAKE_THIS })
            .child(line(words::MOVED_BEFORE, &heir.from)).child(line(words::MOVED_NOW, root))
            .child(div().when(few, |d| d.text_color(rgb(t.warn))).child(count))
            .child(say(words::MOVED_WHAT)).children(heir.replaces.then(|| say(words::MOVED_REPLACES)))
            .child(div().flex().flex_wrap().justify_end().gap(s(6.0)).child(no.debug_selector(|| "heir-no".into()).h(s(28.0)).px(s(12.0)))
                .child(main_button("heir-take", words::MOVED_TAKE).debug_selector(|| "heir-take".into()).on_click(cx.listener(|m, _, w, cx| m.answer_heir(true, w, cx)))))
    }

    pub(super) fn heirs_body(&self, root: &Path, list: &[Heir], cx: &mut Context<Self>) -> Div {
        let t = th();
        let rows: Vec<_> = list.iter().enumerate().map(|(i, h)| {
            let (root, heir) = (root.to_path_buf(), h.clone());
            let state = if h.there { words::MOVED_THERE } else { words::MOVED_GONE };
            let count = if h.marked == 0 { words::MOVED_NO_TAGS.to_string() } else { listing::fill(words::MOVED_COUNT, &[&h.marked, &h.found]) };
            way(div().id(("heir", i))).debug_selector(move || format!("heir-{i}")).flex_none().px(s(10.0)).py(s(6.0)).rounded(s(t.r_button)).border_1().border_color(rgba(0)).cursor_pointer().group(LIT).hover(|x| x.bg(rgb(t.hover)))
                .child(text(h.from.display().to_string()).text_color(rgb(t.item)))
                .child(text(format!("{state}　{count}")).text_size(s(t.size_small)).quiet(t.dim))
                .tooltip(tip(h.from.display().to_string()))
                .on_click(cx.listener(move |m, _, w, cx| {
                    m.close_dialog(w, cx);
                    m.show_dialog(Dialog::Heir { root: root.clone(), heir: heir.clone(), asked: false }, w, cx);
                }))
        }).collect();
        div().flex().flex_col().min_h_0().child(words::MOVED_CHOOSE)
            .child(div().id("heirs").max_h(s(300.0)).overflow_y_scroll().flex().flex_col().children(rows))
            .child(div().flex().justify_end().child(button("heirs-stop", words::CANCEL).h(s(28.0)).px(s(12.0)).on_click(cx.listener(|m, _, w, cx| m.close_dialog(w, cx)))))
    }

    pub(super) fn stray_body(&self, root: &Path, cx: &mut Context<Self>) -> Div {
        let old = root.to_path_buf();
        div().flex().flex_col().child(root.display().to_string()).child(say(words::MOVED_STRAY))
            .child(div().flex().justify_end().gap(s(6.0)).child(button("stray-stop", words::CANCEL).h(s(28.0)).px(s(12.0)).on_click(cx.listener(|m, _, w, cx| m.close_dialog(w, cx))))
                .child(main_button("stray-pick", words::MOVED_PICK_BUTTON).on_click(cx.listener(move |m, _, w, cx| {
                    m.close_dialog(w, cx);
                    m.pick_moved(old.clone(), w, cx);
                }))))
    }

    /// On the first screen, when the last project is not where it was.
    pub(super) fn lost_line(&self, cx: &mut Context<Self>) -> Option<Div> {
        let old = self.projects.lost.clone()?;
        let t = th();
        Some(div().flex_none().max_w_full().flex().flex_wrap().items_center().justify_center().gap(s(10.0)).debug_selector(|| "lost".into())
            .child(div().text_color(rgb(t.warn)).child(listing::fill(words::MOVED_LOST, &[&old.display()])))
            .child(way(button("lost-pick", words::MOVED_PICK_BUTTON)).on_click(cx.listener(move |m, _, w, cx| m.pick_moved(old.clone(), w, cx)))))
    }
}
