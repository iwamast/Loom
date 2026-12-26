//! Dragging files: between panes, onto folders, tabs and favourites, out to other programs and in from them.
use super::*;

/// Files on their way.
pub(super) struct Carry {
    pub paths: Vec<PathBuf>,
    pub at: Point<Pixels>,
    /// From another program, or from here by way of another window.
    pub outside: bool,
    /// Ctrl and Shift.
    pub keys: (bool, bool),
}

/// What happens when they are let go now.
pub(super) struct Aim {
    pub to: String,
    pub copy: bool,
    pub bounds: Bounds<Pixels>,
    pub no: Option<&'static str>,
}

/// Same drive moves, another one copies; Ctrl always copies, Shift always moves.
fn copies(from: &std::path::Path, to: &std::path::Path, (ctrl, shift): (bool, bool)) -> bool {
    ctrl || !shift && !win::same_drive(from, to)
}

impl Main {
    /// Marks the element it is put into as a place to drop files, for as long as there are any.
    pub(super) fn zone(&self, rel: &str, cx: &mut Context<Self>) -> Option<AnyElement> {
        self.carry.as_ref()?;
        let r = rel.to_string();
        let see = cx.processor(move |m, b: Bounds<Pixels>, w: &mut Window, _| {
            // Only what is not scrolled away.
            let b = b.intersect(&w.content_mask().bounds);
            if b.size.width > px(0.0) && b.size.height > px(0.0) {
                m.zones.push((b, r.clone()));
            }
        });
        Some(canvas(see, |_, _, _, _| {}).absolute().top_0().left_0().size_full().into_any_element())
    }

    pub(super) fn aim(&self) -> Option<Aim> {
        let (c, o) = (self.carry.as_ref()?, self.open.as_ref()?);
        let area = |b: &Bounds<Pixels>| f32::from(b.size.width) * f32::from(b.size.height);
        // A folder lies inside its pane: the smallest one is meant.
        let (bounds, to) = self.zones.iter().filter(|z| z.0.contains(&c.at)).min_by(|a, b| area(&a.0).total_cmp(&area(&b.0)))?;
        let dir = o.project.abs(to);
        let copy = copies(c.paths.first()?, &dir, c.keys);
        let no = if c.paths.iter().any(|p| clio_files::win::inside(&dir, p)) {
            Some("自分自身の中には入れられません")
        } else if !copy && c.paths.iter().all(|p| p.parent().is_some_and(|d| clio_files::win::same(d, &dir))) {
            Some("いまと同じフォルダです")
        } else {
            None
        };
        Some(Aim { to: to.clone(), copy, bounds: *bounds, no })
    }

    /// Starts carrying what was pressed.
    pub(super) fn pick_up(&mut self, rel: &str, e: &MouseMoveEvent, cx: &mut Context<Self>) {
        let Some(o) = &self.open else { return };
        let v = self.tabs.cur();
        let paths = if v.selected.contains(rel) { v.selected.iter().map(|r| o.project.abs(r)).collect() } else { vec![o.project.abs(rel)] };
        self.carry = Some(Carry { paths, at: e.position, outside: false, keys: (e.modifiers.control, e.modifiers.shift) });
        cx.notify();
    }

    /// Follows the mouse; hands the files to Windows when it leaves the window.
    pub(super) fn carry_on(&mut self, e: &MouseMoveEvent, window: &Window, cx: &mut Context<Self>) {
        let hwnd = self.hwnd;
        let Some(c) = self.carry.as_mut().filter(|c| !c.outside) else { return };
        (c.at, c.keys) = (e.position, (e.modifiers.control, e.modifiers.shift));
        cx.notify();
        let k = window.scale_factor();
        let out = !Bounds::new(Point::default(), window.viewport_size()).contains(&e.position)
            || hwnd != 0 && win::covered(hwnd, f32::from(e.position.x) * k, f32::from(e.position.y) * k);
        if !out {
            return;
        }
        let Some(Carry { paths, .. }) = self.carry.take() else { return };
        if hwnd == 0 {
            return; // a test
        }
        // The drag runs its own message loop, so it must not start while GPUI's state is borrowed.
        cx.spawn(async move |this, cx| {
            let r = dragout::drag_files(hwnd, &paths);
            release_mouse(hwnd);
            log(|| format!("drag finished: {r:?}"));
            let _ = this.update(cx, |m, cx| {
                m.carry = None;
                if let Err(e) = r {
                    m.error = Some(format!("ドラッグできません: {e:#}"));
                }
                cx.notify();
            });
        })
        .detach();
    }

    /// Files of another program over the window.
    pub(super) fn carried_in(&mut self, paths: &ExternalPaths, at: Point<Pixels>, keys: (bool, bool), cx: &mut Context<Self>) {
        if self.dialogs.is_empty() && self.open.is_some() {
            self.close_quick(cx);
            self.carry = Some(Carry { paths: paths.paths().to_vec(), at, outside: true, keys });
            cx.notify();
        }
    }

    pub(super) fn let_go(&mut self, cx: &mut Context<Self>) {
        let aim = self.aim();
        let Some(c) = self.carry.take() else { return };
        cx.notify();
        match aim {
            Some(Aim { no: None, to, copy, .. }) => self.transfer(c.paths, &to, copy, cx),
            Some(Aim { no: Some(why), .. }) => self.note = Some(why.into()),
            None => {}
        }
    }

    /// The frame around the target, and a label at the mouse that says what will happen.
    pub(super) fn carry_signs(&self) -> Vec<AnyElement> {
        let Some(c) = &self.carry else { return vec![] };
        let (t, aim) = (th(), self.aim());
        let n = c.paths.len();
        let label = match &aim {
            Some(Aim { no: Some(why), .. }) => why.to_string(),
            Some(a) => {
                let root = self.open.as_ref().map_or("", |o| o.project.name.as_str());
                let name = if a.to.is_empty() { root } else { a.to.rsplit('/').next().unwrap() };
                format!("{n} 件を「{name}」へ{}", if a.copy { "コピー" } else { "移動" })
            }
            None => format!("{n} 件"),
        };
        let good = aim.as_ref().is_some_and(|a| a.no.is_none());
        let frame = aim.filter(|a| a.no.is_none()).map(|a| {
            div().absolute().left(a.bounds.left()).top(a.bounds.top()).w(a.bounds.size.width).h(a.bounds.size.height).border_2().border_color(rgb(t.focus)).rounded(s(t.r_button)).into_any_element()
        });
        let tag = div().px(s(8.0)).py(s(4.0)).max_w(s(420.0)).rounded(s(t.r_button)).bg(rgb(t.raised)).border_1().border_color(rgb(if good { t.focus } else { t.raised_edge })).shadow_md()
            .text_size(s(t.size_list)).text_color(rgb(if good { t.strong } else { t.dim })).child(div().truncate().child(label));
        let tag = deferred(anchored().position(c.at + point(s(14.0), s(18.0))).snap_to_window_with_margin(px(4.0)).child(tag)).with_priority(3);
        frame.into_iter().chain([tag.into_any_element()]).collect()
    }
}

#[cfg(test)]
mod tests {
    use super::copies;
    use core::prelude::v1::test;
    use std::path::Path;

    #[test]
    fn move_or_copy() {
        let [c, d, net] = [r"C:\a\x.png", r"d:\b", r"\\srv\share\b"].map(Path::new);
        assert!(!copies(c, Path::new(r"c:\z"), (false, false)) && copies(c, d, (false, false)) && copies(c, net, (false, false)));
        assert!(copies(c, Path::new(r"c:\z"), (true, false)) && !copies(c, d, (false, true)));
    }
}
