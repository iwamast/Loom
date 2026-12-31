//! What happens when a file is opened. All ways to open one end here.
use super::context::On;
use super::dialog::Dialog;
use super::*;
use crate::launch::{App, How};

/// More at once are asked about first.
const MANY: usize = 5;

#[derive(Clone, Copy, PartialEq, Debug)]
enum Way {
    /// Our own large view.
    Look,
    /// The window for models.
    Model,
    /// The program that Windows has for it.
    Windows,
}

/// Decides by what the preview can draw; the filters have no say in it.
fn way(kind: Kind) -> Way {
    match kind {
        Kind::Image => Way::Look,
        Kind::Mesh => Way::Model,
        _ => Way::Windows,
    }
}

impl Main {
    /// Of several, one is looked at and all that need a program get it. `sure`: the user knows how many there are.
    pub(super) fn open_files(&mut self, rels: &[String], sure: bool, window: &mut Window, cx: &mut Context<Self>) {
        let (look, other): (Vec<_>, Vec<_>) = rels.iter().filter(|r| self.entry(r).is_none_or(|e| e.kind != Kind::Dir)).cloned().partition(|r| self.entry(r).is_some_and(|e| way(e.kind) != Way::Windows));
        if other.len() > MANY && !sure {
            return self.show_dialog(Dialog::Many { rels: rels.to_vec() }, window, cx);
        }
        for r in &other {
            self.launch(r, How::Default, cx);
        }
        let anchor = self.tabs.cur().anchor.clone();
        // A set is looked at as such, beginning with the picture in front.
        let v = self.tabs.cur();
        let set = v.lone_set().or(anchor.as_ref().filter(|a| v.selected.contains(*a)).and_then(|a| v.sets.all.get(a)));
        if let Some((id, front)) = set.filter(|x| x.parts.iter().all(|p| look.contains(&p.rel))).map(|x| (x.entry.rel.clone(), x.front().to_string())) {
            self.note_opened(&front);
            return self.look_at(&id, false, cx);
        }
        if let Some(r) = anchor.filter(|a| look.contains(a)).or(look.first().cloned()) {
            match self.entry(&r).map(|e| way(e.kind)) {
                Some(Way::Model) => self.open_model(&r, cx),
                _ => {
                    self.note_opened(&r);
                    self.look_at(&r, false, cx)
                }
            }
        }
    }

    pub(super) fn launch(&mut self, rel: &str, how: How, cx: &mut Context<Self>) {
        let Some(o) = &self.open else { return };
        let path = o.project.abs(rel);
        let name = path.file_name().map_or(rel.to_string(), |n| n.to_string_lossy().into_owned());
        log(|| format!("opening {rel} {how:?}"));
        self.note_opened(rel);
        self.note = (how != How::Ask).then(|| format!("開いています: {name}"));
        cx.notify();
        // Tests must not start what is installed here.
        #[cfg(test)]
        self.launched.push((path, how));
        #[cfg(not(test))]
        {
            let (tx, rx) = futures::channel::oneshot::channel();
            crate::launch::launch(path, how, self.hwnd, move |r| drop(tx.send(r)));
            cx.spawn(async move |this, cx| {
                if let Ok(Err(e)) = rx.await {
                    let _ = this.update(cx, |m, cx| {
                        m.note = None;
                        m.error = Some(format!("「{name}」を開けません: {e}"));
                        cx.notify();
                    });
                }
            })
            .detach();
        }
    }

    /// Asks Windows for the programs of a file, for the menu that waits for them.
    pub(super) fn find_apps(&mut self, rel: &str, cx: &mut Context<Self>) {
        self.apps = None;
        let Some(o) = &self.open else { return };
        let (path, rel) = (o.project.abs(rel), rel.to_string());
        let job = cx.background_executor().spawn(async move {
            if cfg!(test) { vec![App { name: "A（既定）".into(), id: None }, App { name: "B".into(), id: Some("b".into()) }] } else { crate::launch::apps(&path) }
        });
        cx.spawn(async move |this, cx| {
            let v = job.await;
            let _ = this.update(cx, |m, cx| {
                if m.context_is(On::OpenWith, &rel) {
                    m.apps = Some(v);
                    m.refresh_context();
                    cx.notify();
                }
            });
        })
        .detach();
    }

    pub(super) fn many_body(&self, rels: &[String], cx: &mut Context<Self>) -> Div {
        let n = rels.iter().filter(|r| self.entry(r).is_none_or(|e| e.kind != Kind::Dir && way(e.kind) == Way::Windows)).count();
        div().flex().flex_col().child(format!("{n} 個のファイルを、それぞれ関連付けられたアプリで開きます。よろしいですか？")).child(
            div().flex().justify_end().gap(s(6.0))
                .child(frame::button("many-no", "キャンセル").h(s(28.0)).px(s(12.0)).on_click(cx.listener(|m, _, w, cx| m.close_dialog(w, cx))))
                .child(dialog::main_button("many-yes", format!("{n} 個を開く")).on_click(cx.listener(|m, _, w, cx| m.open_many(w, cx)))),
        )
    }

    pub(super) fn open_many(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(Dialog::Many { rels }) = self.dialogs.front() else { return };
        let rels = rels.clone();
        self.close_dialog(window, cx);
        self.open_files(&rels, true, window, cx);
    }
}
