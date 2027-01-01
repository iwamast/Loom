//! Saved tabs: all of them together as a workspace, or a single one. Each is the user's own, for one project.
use super::context::On;
use super::dialog::{Dialog, done_button};
use super::files::Back;
use super::frame::{button, icon_button};
use super::setup::field;
use super::*;
use loom_catalog::{Space, TabPref};

/// What gets a name.
#[derive(Clone, Copy, PartialEq, Debug)]
pub(super) enum Naming {
    /// All tabs.
    Space,
    /// The tab with this number.
    Tab(usize),
    /// What is saved already.
    Old(u64),
}

impl Naming {
    pub fn title(self) -> &'static str {
        match self {
            Self::Space => "ワークスペースを保存",
            Self::Tab(_) => "タブを保存",
            Self::Old(_) => "名前を変更",
        }
    }
}

impl Main {
    pub(super) fn space_button(&self, cx: &mut Context<Self>) -> impl IntoElement + use<> {
        icon_button("spaces", "spaces", "ワークスペースと、保存したタブ", false).on_click(cx.listener(|m, e: &ClickEvent, w, cx| m.open_context(On::Spaces, vec![], e.position(), w, cx)))
    }

    fn saved_tab(&self, id: usize) -> Option<TabPref> {
        let i = self.tabs.list.iter().position(|t| t.id == id)?;
        self.tabs.save().into_iter().nth(i)
    }

    /// What is saved where nothing else is said.
    fn first_name(&self, n: Naming) -> String {
        match n {
            Naming::Space => format!("ワークスペース {}", self.spaces.list.iter().filter(|s| !s.one).count() + 1),
            Naming::Tab(id) => self.tab_face(id).0,
            Naming::Old(id) => self.spaces.get(id).map_or(String::new(), |s| s.name.clone()),
        }
    }

    pub(super) fn ask_name(&mut self, n: Naming, window: &mut Window, cx: &mut Context<Self>) {
        let name = self.first_name(n);
        let input = cx.new(input::TextInput::new);
        input.update(cx, |i, cx| {
            i.set_text(&name, cx);
            i.select_all(cx);
        });
        let focus = input.read(cx).focus.clone();
        self.show_dialog(Dialog::Name { input, what: n }, window, cx);
        window.focus(&focus, cx);
    }

    pub(super) fn named(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(Dialog::Name { input, what }) = self.dialogs.front() else { return };
        let (name, what) = (input.read(cx).text().trim().to_string(), *what);
        if name.is_empty() {
            return;
        }
        self.close_dialog(window, cx);
        let (tabs, at) = match what {
            Naming::Space => (self.tabs.save(), self.tabs.at),
            Naming::Tab(id) => (self.saved_tab(id).into_iter().collect(), 0),
            Naming::Old(id) => {
                let r = self.spaces.edit(|s| {
                    let x = s.get_mut(id).filter(|x| x.name != name)?;
                    x.name = name;
                    Some(())
                });
                self.kept(r, cx);
                return;
            }
        };
        if tabs.is_empty() {
            return;
        }
        let one = what != Naming::Space;
        let r = self.spaces.edit(|s| Some(s.add(Space { id: 0, name: name.clone(), one, tabs, at })));
        if self.kept(r, cx).is_some() {
            self.note = Some(format!("{}「{name}」を保存しました", if one { "タブ" } else { "ワークスペース" }));
        }
    }

    pub(super) fn name_body(&self, input: &Entity<input::TextInput>, window: &Window, cx: &mut Context<Self>) -> Div {
        div().flex().flex_col()
            .child(div().flex().items_center().gap(s(8.0)).child(div().flex_none().child("名前")).child(field(input, window, cx)))
            .child(div().flex().justify_end().gap(s(6.0))
                .child(button("name-cancel", "キャンセル").h(s(28.0)).px(s(12.0)).on_click(cx.listener(|m, _, w, cx| m.close_dialog(w, cx))))
                .child(done_button("name-save", "保存").on_click(cx.listener(|m, _, w, cx| m.named(w, cx)))))
    }

    /// A workspace takes the place of all tabs, a single tab comes beside the current one.
    pub(super) fn open_space(&mut self, id: u64, cx: &mut Context<Self>) {
        let Some(x) = self.spaces.get(id).cloned() else { return };
        if x.one {
            return self.change_tabs(|m| x.tabs.iter().for_each(|t| m.tabs.insert(t)), cx);
        }
        self.tabs_before = Some((self.tabs.save(), self.tabs.at));
        self.put_tabs(x.tabs, x.at, cx);
        self.note = Some(format!("ワークスペース「{}」を開きました", x.name));
    }

    /// To how it was before a workspace was opened, and there again the next time.
    pub(super) fn tabs_back(&mut self, cx: &mut Context<Self>) {
        if let Some((tabs, at)) = self.tabs_before.take() {
            self.tabs_before = Some((self.tabs.save(), self.tabs.at));
            self.put_tabs(tabs, at, cx);
            self.note = Some("前のタブに戻しました".into());
        }
    }

    fn put_tabs(&mut self, tabs: Vec<TabPref>, tab: usize, cx: &mut Context<Self>) {
        // Folders that are gone since give way to the nearest one above when the list is made.
        self.change_tabs(|m| m.tabs = work::Tabs::load(&Prefs { tabs, tab, ..Prefs::default() }), cx);
    }

    pub(super) fn overwrite_space(&mut self, id: u64, cx: &mut Context<Self>) {
        let (all, at) = (self.tabs.save(), self.tabs.at);
        let r = self.spaces.edit(|s| {
            let x = s.get_mut(id)?;
            (x.tabs, x.at) = if x.one { (vec![all.get(at)?.clone()], 0) } else { (all, at) };
            Some(x.name.clone())
        });
        if let Some(name) = self.kept(r, cx) {
            self.note = Some(format!("「{name}」を上書きしました"));
        }
    }

    pub(super) fn drop_space(&mut self, id: u64, cx: &mut Context<Self>) {
        let r = self.spaces.edit(|s| {
            let at = s.list.iter().position(|x| x.id == id)?;
            Some((at, s.list.remove(at)))
        });
        if let Some((at, space)) = self.kept(r, cx) {
            self.took(format!("「{}」の削除", space.name), Back::Space { at, space });
        }
    }
}
