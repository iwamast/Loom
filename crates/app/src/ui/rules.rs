//! Collections that fill themselves: what was opened, and the window to make and change them.
use super::dialog::{Dialog, done_button};
use super::frame::button;
use super::places::{COLL, coll_of};
use super::setup::field;
use super::*;
use crate::filter::KINDS;
use loom_catalog::{Collection, Opened, Place, Rule};

/// What they can hold: how the file calls it, and its name.
const FROM: [(&str, &str); 5] = [
    ("opened", "最近開いたファイル"),
    ("opened-dirs", "最近開いたフォルダ"),
    ("added", "最近追加したファイル"),
    ("changed", "最近更新したファイル"),
    ("", "すべてのファイル"),
];
const DAYS: [(u32, &str); 5] = [(1, "1 日以内"), (7, "7 日以内"), (30, "30 日以内"), (365, "1 年以内"), (0, "期間なし")];

pub(super) struct RuleForm {
    /// None for a new one.
    id: Option<u64>,
    pub name: Entity<input::TextInput>,
    /// The name was made up from what is chosen, and goes along with it.
    given: String,
    rule: Rule,
    filter: Filter,
}

impl RuleForm {
    pub fn title(&self) -> &'static str {
        if self.id.is_some() { "オートコレクションの条件" } else { "オートコレクションを作る" }
    }
}

/// "最近開いたテクスチャ・HDA", as long as the user gives no name.
fn name_of(from: &str, kinds: u8) -> String {
    let base = FROM.iter().find(|f| f.0 == from).map_or(FROM[4].1, |f| f.1);
    let v: Vec<_> = KINDS.iter().enumerate().filter(|(i, _)| kinds & 1 << i != 0).map(|k| *k.1).collect();
    match base.strip_suffix("ファイル") {
        Some(b) if !v.is_empty() => format!("{b}{}", v.join("・")),
        _ => base.into(),
    }
}

/// Both have to agree.
fn both(a: &Filter, b: &Filter) -> Filter {
    let bits = |a: u8, b: u8| if a == 0 || b == 0 || a & b == 0 { if b == 0 { a } else { b } } else { a & b };
    let mut my = a.my.clone();
    my.extend(b.my.iter().filter(|f| !a.has(f.id)).cloned());
    Filter {
        text: [a.text.trim(), b.text.trim()].iter().filter(|t| !t.is_empty()).copied().collect::<Vec<_>>().join(" "),
        kinds: bits(a.kinds, b.kinds), res: bits(a.res, b.res), tris: bits(a.tris, b.tris), sizes: bits(a.sizes, b.sizes), times: bits(a.times, b.times),
        tags: a.tags.union(&b.tags).cloned().collect(), my,
    }
}

impl Main {
    // ---- what was opened ----

    pub(super) fn note_opened(&mut self, rel: &str) {
        if self.entries.contains_key(rel) {
            self.visits.push((rel.to_string(), filter::clock().0));
        }
    }

    /// Not at once, so that going through folders never waits for the disk.
    pub(super) fn keep_opened(&mut self) -> bool {
        let all = &self.entries;
        let v: Vec<_> = self.visits.drain(..).filter_map(|(r, at)| all.get(&r).map(|e| (Place::of(e), e.kind == Kind::Dir, at))).collect();
        if v.is_empty() || self.open.is_none() {
            return false;
        }
        let r = self.opened.edit(|o| {
            v.into_iter().for_each(|(p, dir, at)| o.push(p, dir, at));
            Some(())
        });
        if let Err(e) = r {
            self.error = Some(format!("{e:#}"));
        }
        true
    }

    /// The last ones first.
    fn opened_since(&self, dirs: bool, since: i64) -> Vec<&Entry> {
        let o: &Opened = &self.opened;
        if dirs { &o.dirs } else { &o.files }.iter().filter(|v| v.at >= since).filter_map(|v| self.entries.get(&v.place.path)).filter(|e| (e.kind == Kind::Dir) == dirs).collect()
    }

    /// What a rule finds. One made by a newer version, or by hand, shows nothing rather than everything.
    pub(super) fn rule_files(&self, r: &Rule) -> Vec<&Entry> {
        let Ok(f) = serde_json::from_value::<Filter>(r.filter.clone()) else { return vec![] };
        self.found_by(r, &f)
    }

    fn found_by(&self, r: &Rule, f: &Filter) -> Vec<&Entry> {
        let since = if r.days == 0 { i64::MIN } else { filter::clock().0 - i64::from(r.days) * filter::DAY };
        let dir = r.dir.as_ref().map_or("", |d| d.path.as_str());
        let all = || filter::searched(&self.entries, dir, if r.dir.is_none() || r.deep { Scope::Below } else { Scope::Folder });
        let dirs = r.from.as_deref() == Some("opened-dirs");
        let mut v = match r.from.as_deref() {
            None => all(),
            Some("added") => all().into_iter().filter(|e| e.added >= since).collect(),
            Some("changed") => all().into_iter().filter(|e| e.mtime >= since).collect(),
            Some("opened" | "opened-dirs") => self.opened_since(dirs, since),
            _ => return vec![],
        };
        // Kinds and own filters are about files, and cannot be chosen for folders.
        let f = &if dirs { Filter { kinds: 0, my: vec![], ..f.clone() } } else { f.clone() };
        filter::narrow(&mut v, &self.marks, f, if dir.is_empty() { 0 } else { dir.len() + 1 });
        v.retain(|e| (e.kind == Kind::Dir) == dirs);
        v
    }

    fn own_rule(&self, folder: &str) -> Option<&Collection> {
        coll_of(folder)?.parse().ok().and_then(|i| self.colls.get(i)).filter(|c| c.rule.is_some())
    }

    /// Whether what is in this place comes in an order of its own as long as the user asks for no other.
    pub(super) fn by_opening(&self, folder: &str) -> bool {
        self.own_rule(folder).and_then(|c| c.rule.as_ref()?.from.as_deref()).is_some_and(|f| f.starts_with("opened"))
    }

    pub(super) fn is_rule(&self, folder: &str) -> bool {
        self.own_rule(folder).is_some()
    }

    /// The filters that are on become part of the collection on screen.
    pub(super) fn add_to_rule(&mut self, cx: &mut Context<Self>) {
        let v = self.tabs.cur();
        let (Some(c), (f, _)) = (self.own_rule(&v.p.folder), v.asks()) else { return };
        let (id, name, r) = (c.id, c.name.clone(), c.rule.clone().unwrap());
        let Ok(old) = serde_json::from_value::<Filter>(r.filter.clone()) else { return };
        let filter = serde_json::to_value(both(&old, f)).unwrap();
        let r = self.colls.edit(|c| c.set_rule(id, Rule { filter, ..r }));
        if self.kept(r, cx).is_some() {
            self.clear_filter(cx);
            self.note = Some(format!("コレクション「{name}」の条件に加えました（右クリックの「条件を編集…」で外せます）"));
            self.colls_changed(cx);
        }
    }

    // ---- making and changing ----

    pub(super) fn open_rule(&mut self, id: Option<u64>, window: &mut Window, cx: &mut Context<Self>) {
        let old = id.and_then(|i| self.colls.get(i)).and_then(|c| Some((c.name.clone(), c.rule.clone()?)));
        let (name, rule) = old.unwrap_or_else(|| (FROM[0].1.into(), Rule { dir: None, deep: true, from: Some(FROM[0].0.into()), days: 30, filter: serde_json::to_value(Filter::default()).unwrap() }));
        let Ok(filter) = serde_json::from_value(rule.filter.clone()) else {
            self.note = Some("新しい版で作られた条件なので、ここでは編集できません".into());
            return cx.notify();
        };
        let input = cx.new(input::TextInput::new);
        input.update(cx, |i, cx| {
            i.set_text(&name, cx);
            i.select_all(cx);
        });
        let focus = input.read(cx).focus.clone();
        self.show_dialog(Dialog::Rule(RuleForm { id, name: input, given: if id.is_some() { String::new() } else { name }, rule, filter }), window, cx);
        window.focus(&focus, cx);
    }

    fn change_rule(&mut self, f: impl FnOnce(&mut RuleForm), cx: &mut Context<Self>) {
        if let Some(Dialog::Rule(x)) = self.dialogs.front_mut() {
            f(x);
        }
        cx.notify();
    }

    fn choose_from(&mut self, i: usize, cx: &mut Context<Self>) {
        let Some(Dialog::Rule(x)) = self.dialogs.front_mut() else { return };
        x.rule.from = Some(FROM[i].0.to_string()).filter(|f| !f.is_empty());
        self.name_rule(cx);
    }

    /// A name that the user has typed stays.
    fn name_rule(&mut self, cx: &mut Context<Self>) {
        let Some(Dialog::Rule(x)) = self.dialogs.front_mut() else { return };
        if x.name.read(cx).text() == x.given {
            x.given = name_of(x.rule.from.as_deref().unwrap_or(""), x.filter.kinds);
            let name = x.given.clone();
            x.name.update(cx, |n, cx| n.set_text(&name, cx));
        }
        cx.notify();
    }

    pub(super) fn save_rule_form(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(Dialog::Rule(x)) = self.dialogs.front() else { return };
        let (id, name) = (x.id, x.name.read(cx).text().trim().to_string());
        let rule = Rule { filter: serde_json::to_value(&x.filter).unwrap(), ..x.rule.clone() };
        if name.is_empty() {
            return;
        }
        self.close_dialog(window, cx);
        let r = self.colls.edit(|c| match id {
            Some(id) => {
                let named = c.rename(id, &name).is_some();
                let ruled = c.set_rule(id, rule).is_some();
                (named || ruled).then_some(id)
            }
            None => Some(c.create(&name, Some(rule))),
        });
        if let Some(new) = self.kept(r, cx) {
            self.show_section(sidebar::Section::Collections);
            self.colls_changed(cx);
            if id.is_none() {
                self.open_place(format!("{COLL}{new}"), cx);
            }
        }
    }

    pub(super) fn rule_body(&self, x: &RuleForm, window: &Window, cx: &mut Context<Self>) -> Div {
        let t = th();
        let line = |label: &'static str| div().flex().items_start().gap(s(8.0)).child(div().w(s(52.0)).h(s(24.0)).flex_none().flex().items_center().quiet(t.dim).child(label));
        let look = |b: Stateful<Div>, on: bool| b.h(s(24.0)).when(on, |b| b.bg(rgb(t.selected)).border_color(rgb(t.accent)).text_color(rgb(t.strong)));
        let row = || div().flex_1().min_w_0().flex().flex_wrap().gap(s(4.0));
        let from = x.rule.from.as_deref().unwrap_or("");
        let what = FROM.iter().enumerate().map(|(i, f)| look(button(("rule-from", i), f.1).debug_selector(move || format!("rule-from-{i}")), from == f.0).on_click(cx.listener(move |m, _, _, cx| m.choose_from(i, cx)))).collect::<Vec<_>>();
        let days = DAYS.iter().enumerate().map(|(i, d)| look(button(("rule-days", i), d.1), x.rule.days == d.0).on_click(cx.listener(move |m, _, _, cx| m.change_rule(|x| x.rule.days = d.0, cx)))).collect::<Vec<_>>();
        // Folders are of no kind.
        let dirs = from == "opened-dirs";
        let kinds = KINDS.iter().enumerate().map(|(i, k)| look(button(("rule-kind", i), *k).debug_selector(move || format!("rule-kind-{i}")), x.filter.kinds & 1 << i != 0).on_click(cx.listener(move |m, _, _, cx| {
                m.change_rule(|x| x.filter.kinds ^= 1 << i, cx);
                m.name_rule(cx);
            }))).collect::<Vec<_>>();
        // Those that were deleted since still count.
        let gone = x.filter.my.iter().filter(|f| !self.mine.list.iter().any(|o| o.id == f.id));
        let mine = self.mine.list.iter().chain(gone).cloned().map(|f| {
            let on = x.filter.has(f.id);
            look(button(("rule-mine", f.id as usize), f.name.clone()), on).max_w(s(200.0)).child(div().flex_none().size(s(8.0)).ml(s(5.0)).rounded(s(4.0)).bg(rgb(f.color))).on_click(cx.listener(move |m, _, _, cx| {
                let f = f.clone();
                m.change_rule(|x| if x.filter.has(f.id) { x.filter.my.retain(|o| o.id != f.id) } else { x.filter.my.push(f) }, cx)
            }))
        }).collect::<Vec<_>>();
        let rest = [Some(x.filter.text.trim().to_string()).filter(|t| !t.is_empty()).map(|t| format!("「{t}」を検索"))].into_iter().flatten()
            .chain(x.filter.tags.iter().map(|t| format!("タグ「{t}」")))
            .chain((x.filter.res | x.filter.tris | x.filter.sizes | x.filter.times != 0).then(|| "検索パネルの条件".to_string())).collect::<Vec<_>>().join("、");
        let rest = (!rest.is_empty()).then(|| line("ほか").child(row().items_center().child(rest).child(look(button("rule-rest", "外す"), false).on_click(cx.listener(|m, _, _, cx| m.change_rule(|x| x.filter = Filter { kinds: x.filter.kinds, my: std::mem::take(&mut x.filter.my), ..Default::default() }, cx))))));
        let place = x.rule.dir.as_ref().filter(|_| !from.starts_with("opened")).map(|d| line("場所").child(row().items_center().child(self.place_text(&d.path)).children((!x.rule.deep).then_some("（サブフォルダは除く）"))));
        let n = self.found_by(&x.rule, &x.filter).len();
        div().flex().flex_col()
            .child(line("名前").child(field(&x.name, window, cx)))
            .child(line("中身").child(row().children(what)))
            .children((!from.is_empty()).then(|| line("期間").child(row().children(days))))
            .children(place)
            .children((!dirs).then(|| line("フィルタ").child(row().children(kinds).children(mine))))
            .children(rest)
            .child(div().flex().items_center().gap(s(6.0)).child(div().flex_1().quiet(t.dim).child(format!("いま {} 件", listing::thousands(n as u64))))
                .child(button("rule-cancel", "キャンセル").h(s(28.0)).px(s(12.0)).on_click(cx.listener(|m, _, w, cx| m.close_dialog(w, cx))))
                .child(done_button("rule-save", "保存").debug_selector(|| "rule-save".into()).on_click(cx.listener(|m, _, w, cx| m.save_rule_form(w, cx)))))
    }
}
