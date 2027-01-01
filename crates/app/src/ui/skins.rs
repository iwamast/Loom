//! What is on the materials of a model, as the quick look and the window of a model show it: which pictures are read for
//! it, where they are, and what is in each of them.
use super::frame::text;
use super::*;
use crate::listing::fill;
use crate::pictures::{self, Found, inside};
use std::path::Path;
use clio_thumbnailer::looks::{Coat, Looks};
use clio_viewer::{Cmd, Cover, Info, Paint, Space, Tones};

/// A picture that the viewer may be told to read.
#[derive(Clone)]
pub(super) struct Skin {
    pub name: String,
    pub found: Found,
    /// Nothing else is shown in its place.
    pub used: bool,
    /// The viewer has said how it went, and why it cannot be read.
    pub done: bool,
    pub error: Option<String>,
}

impl Skin {
    fn new(name: String, found: Found) -> Self {
        Self { name, found, used: true, done: false, error: None }
    }

    pub fn file(&self) -> Option<&PathBuf> {
        match &self.found {
            Found::Here(p) | Found::Outside(p) => Some(p),
            _ => None,
        }
    }
}

/// What the project knows about a model beyond the file.
#[derive(Clone, Default, PartialEq)]
pub(super) struct Near {
    /// Files of the project with the names of its pictures, and their keys.
    files: Vec<Vec<(String, u64)>>,
    /// For each material: what Unreal shows on it, and where it is there.
    coats: Vec<Option<Coat>>,
    places: Vec<Option<String>>,
}

/// What Unreal has on materials, by their names.
#[derive(Default)]
pub(super) struct Known {
    pub looks: Looks,
    pub places: Looks<String>,
}

#[derive(Clone, Default)]
pub(super) struct Sought {
    pub near: Near,
    /// As in `Info::textures`, and then those of Unreal.
    pub skins: Vec<Skin>,
    covers: Vec<Option<Cover>>,
}

/// Looks for the pictures. Unreal comes first, then what the file says, as for the thumbnails.
pub(super) fn seek(root: &Path, path: &Path, rel: &str, info: &Info, near: Near) -> Sought {
    let dir = rel.rsplit_once('/').map_or("", |r| r.0);
    let mut skins: Vec<Skin> = info.textures.iter().enumerate().map(|(i, t)| {
        let same: Vec<String> = near.files.get(i).into_iter().flatten().map(|n| n.0.clone()).collect();
        Skin::new(pictures::last(t).into(), pictures::find(root, path, dir, t, &same))
    }).collect();
    let covers: Vec<Option<Cover>> = near.coats.iter().map(|c| match c.as_ref()? {
        Coat::Color(c) => Some(Cover::Color(*c)),
        Coat::Picture(p, _) => {
            let found = match pictures::online(p) {
                Some(false) => Found::Here(p.clone()),
                Some(true) => Found::Online(p.clone()),
                None => Found::Missing,
            };
            let there = matches!(found, Found::Here(_));
            let name = p.file_name().map_or(String::new(), |n| n.to_string_lossy().into_owned());
            let old = skins.iter().skip(info.textures.len()).position(|s| s.name == name && s.found == found);
            let n = info.textures.len() + old.unwrap_or(skins.len() - info.textures.len());
            if old.is_none() {
                skins.push(Skin::new(name, found));
            }
            there.then_some(Cover::Picture(n))
        }
    }).collect();
    for n in 0..info.textures.len() as u32 {
        let mut of = info.slots.iter().zip(&covers).filter(|(s, _)| s.base == Some(n) || s.cut == Some(n)).peekable();
        skins[n as usize].used = of.peek().is_none() || of.any(|(s, c)| s.cut == Some(n) || c.is_none());
    }
    Sought { near, skins, covers }
}

/// One material, as it is told.
struct Worn {
    name: String,
    place: Option<String>,
    /// The picture, how its path is written, and why it cannot be seen.
    picture: Option<(Option<PathBuf>, String, Option<String>)>,
    color: Option<u32>,
}

impl Sought {
    /// Tells the viewer what to read.
    pub fn textures(&self, seq: u64) -> Cmd {
        Cmd::Textures { seq, files: self.files(), covers: self.covers.clone(), fabrics: vec![] }
    }

    pub fn files(&self) -> Vec<Option<PathBuf>> {
        self.skins.iter().map(|s| s.file().filter(|_| s.used).cloned()).collect()
    }

    fn worn(&self, info: &Info, root: &Path) -> Vec<Worn> {
        info.slots.iter().enumerate().map(|(i, s)| {
            let cover = self.covers.get(i).copied().flatten();
            let n = match cover {
                Some(Cover::Picture(n)) => Some(n),
                Some(Cover::Color(_)) => None,
                None => s.base.map(|b| b as usize),
            };
            let picture = n.and_then(|n| self.skins.get(n)).map(|k| match &k.found {
                Found::Here(p) | Found::Outside(p) => (Some(p.clone()), inside(p, root).unwrap_or_else(|| p.display().to_string()), k.error.clone()),
                Found::Online(p) => (None, p.display().to_string(), Some(words::PIC_ONLINE.into())),
                Found::Missing => (None, k.name.clone(), Some(words::PIC_MISSING.into())),
            });
            let color = match cover {
                Some(Cover::Color(c)) => Some(c),
                _ => s.color.filter(|_| picture.is_none()),
            };
            Worn { name: s.name.clone(), place: self.near.places.get(i).cloned().flatten(), picture, color: color.map(|c| c.iter().fold(0, |v, b| v << 8 | *b as u32)) }
        }).collect()
    }
}

/// What is in the pictures that somebody asked about, and which of them is unfolded.
#[derive(Default)]
pub(super) struct Asked {
    open: Option<PathBuf>,
    known: HashMap<PathBuf, Result<Tones, String>>,
}

impl Asked {
    /// Unfolds a picture, or folds it. Says what has to be asked for that.
    pub fn turn(&mut self, p: PathBuf) -> Option<Cmd> {
        if self.open.as_ref() == Some(&p) {
            self.open = None;
            return None;
        }
        self.open = Some(p.clone());
        (!self.known.contains_key(&p)).then_some(Cmd::Tones { path: p })
    }

    pub fn hear(&mut self, path: PathBuf, tones: Result<Tones, String>) {
        self.known.insert(path, tones);
    }
}

impl Main {
    /// Files of the project with each of these names, and their keys.
    fn same_names(&self, names: &[String]) -> Vec<Vec<(String, u64)>> {
        let mut v = vec![vec![]; names.len()];
        if names.is_empty() {
            return v;
        }
        for e in self.entries.values().filter(|e| e.kind != Kind::Dir) {
            let n = e.name();
            // Nearly all differ in length already, unless that changes with the case.
            if !n.is_ascii() || names.iter().any(|x| x.len() == n.len()) {
                let n = n.to_lowercase();
                (0..names.len()).filter(|&i| names[i] == n).for_each(|i| v[i].push((e.rel.clone(), e.key)));
            }
        }
        v
    }

    pub(super) fn near(&self, rel: &str, info: &Info) -> Near {
        let names: Vec<String> = info.textures.iter().map(|t| pictures::last(t).to_lowercase()).collect();
        let stem = Path::new(rel).file_stem().unwrap_or_default().to_string_lossy();
        let only = info.slots.len() == 1;
        let k = &self.ue.known;
        Near {
            files: self.same_names(&names),
            coats: info.slots.iter().map(|s| k.looks.of(&stem, &s.name, only).cloned()).collect(),
            places: info.slots.iter().map(|s| k.places.of(&stem, &s.name, only).cloned()).collect(),
        }
    }

    /// What the surface of a model looks like, the same in the quick look and in the window.
    pub(super) fn paint_of_models(&self) -> Paint {
        match self.layout.paint.as_deref() {
            Some("materials") => Paint::Materials,
            Some("slots") => Paint::Slots,
            Some("colors") => Paint::Colors,
            _ => Paint::Clay,
        }
    }

    pub(super) fn keep_paint(&mut self, p: Paint) {
        self.layout.paint = match p {
            Paint::Clay => None,
            Paint::Materials => Some("materials".into()),
            Paint::Slots => Some("slots".into()),
            Paint::Colors => Some("colors".into()),
        };
    }
}

// ---- drawing ----

/// A path that goes on in the next line only after a `/`.
pub(super) fn path_text(p: &str) -> Div {
    pieces(p, &['/', '\\'])
}

/// A name of a file or a material: only between its words.
pub(super) fn name_text(n: &str) -> Div {
    pieces(n, &['_', '-', ' '])
}

fn pieces(p: &str, ends: &[char]) -> Div {
    div().flex().flex_wrap().min_w_0().children(p.split_inclusive(ends).map(|x| text(x.to_string()).max_w_full()))
}

fn line(name: &'static str, value: impl IntoElement) -> Div {
    let t = th();
    div().flex().gap(s(8.0)).text_size(s(t.size_small)).child(div().flex_none().quiet(t.faint).child(name)).child(div().flex_1().min_w_0().flex().justify_end().text_color(rgb(t.item)).child(value))
}

/// The materials of a model. A click on a picture tells what is in it.
pub(super) fn material_list<V: 'static>(info: &Info, sought: &Sought, root: &Path, asked: &Asked, turn: fn(&mut V, PathBuf, &mut Context<V>), cx: &mut Context<V>) -> Vec<Div> {
    let t = th();
    sought.worn(info, root).into_iter().enumerate().map(|(i, w)| {
        let name = if w.name.is_empty() { words::NO_NAME.to_string() } else { w.name };
        let chip = w.color.map(|c| div().flex().items_center().gap(s(6.0)).child(div().size(s(12.0)).flex_none().rounded(s(2.0)).border_1().border_color(rgb(t.raised_edge)).bg(rgb(c))).child(format!("#{c:06x}")));
        let bare = w.picture.is_none() && chip.is_none();
        let picture = w.picture.map(|(file, at, why)| {
            let open = file.is_some() && asked.open == file;
            let what = open.then(|| match file.as_ref().and_then(|p| asked.known.get(p)) {
                None => div().quiet(t.faint).child(words::IMAGE_LOADING),
                Some(Err(e)) => div().text_color(rgb(t.warn)).child(e.clone()),
                Some(Ok(x)) => div().flex().flex_col().gap(s(4.0)).children(tone_facts(x).into_iter().map(|(k, v)| line(k, v))).child(chart(x, 0)).children(tone_range(x).into_iter().map(|(k, v)| line(k, v))),
            });
            let head = div().id(("worn", i)).debug_selector(move || format!("worn-{i}")).flex().items_start().gap(s(4.0)).mx(s(-4.0)).px(s(4.0)).py(s(2.0)).rounded(s(t.r_button)).text_color(rgb(t.item))
                .child(div().flex_none().pt(s(4.0)).size(s(9.0)).children(file.is_some().then(|| icon(if open { "down" } else { "right" }, 9.0, t.dim))))
                .child(div().flex_1().min_w_0().child(path_text(&at)).children(why.map(|w| div().text_color(rgb(t.warn)).child(w))));
            let head = match file {
                Some(p) => head.cursor_pointer().group(LIT).hover(|x| x.bg(rgb(t.hover))).on_click(cx.listener(move |m, _, _, cx| turn(m, p.clone(), cx))),
                None => head,
            };
            div().flex().flex_col().gap(s(4.0)).child(head).children(what.map(|w| div().pl(s(13.0)).pb(s(4.0)).child(w)))
        });
        div().flex().flex_col().gap(s(1.0)).text_size(s(t.size_small))
            .child(text(name).font_weight(FontWeight::SEMIBOLD).text_color(rgb(t.strong)))
            .children(w.place.map(|p| path_text(&p).quiet(t.faint)))
            .children(picture).children(chip).when(bare, |d| d.child(div().quiet(t.faint).child(words::NO_PICTURE)))
    }).collect()
}

pub(super) fn tone_facts(x: &Tones) -> Vec<(&'static str, String)> {
    let space = match &x.space {
        Space::Unsaid => words::SPACE_UNSAID.to_string(),
        Space::Named(n) => n.clone(),
        Space::Gamma(g) => fill(words::SPACE_GAMMA, &[g]),
        Space::Linear(None) => words::SPACE_LINEAR.into(),
        Space::Linear(Some(p)) => fill(words::NAME_AND_WHY, &[&words::SPACE_LINEAR, p]),
    };
    vec![(words::RESOLUTION, format!("{} × {}", x.width, x.height)), (words::BIT_DEPTH, depth(x.bits, x.float, x.channels)), (words::SPACE, space)]
}

pub(super) fn depth(bits: u8, float: bool, channels: u8) -> String {
    format!("{bits} bit{} × {channels} ch", if float { " float" } else { "" })
}

pub(super) fn tone_range(x: &Tones) -> Vec<(&'static str, String)> {
    let n = |v: f32| match v.abs() {
        a if !x.float || a >= 1000.0 => format!("{v:.0}"),
        a if a >= 10.0 => format!("{v:.1}"),
        _ => format!("{v:.3}"),
    };
    let mut v = vec![(words::RANGE, format!("{} 〜 {}", n(x.min), n(x.max)))];
    if x.over > 0.0 {
        let p = x.over * 100.0;
        v.push((words::OVER, if p < 0.1 { "< 0.1%".into() } else { format!("{p:.1}%") }));
    }
    v
}

/// Which of the bins are drawn, and in which colour. `channel` as in `Opts`.
fn curves(n: usize, channel: u8) -> Vec<(usize, u32)> {
    const RGB: [u32; 3] = [0xe05a5a, 0x58b868, 0x5a8cf0];
    let gray = th().item;
    match (n, channel) {
        (1 | 2, 0..=3) => vec![(0, gray)],
        (2, _) => vec![(1, gray)],
        (3 | 4, 0) => (0..3).map(|i| (i, RGB[i])).collect(),
        (3 | 4, c @ 1..=3) => vec![(c as usize - 1, RGB[c as usize - 1])],
        (4, _) => vec![(3, gray)],
        _ => vec![],
    }
}

/// The highest one that counts for the height. Black and white alone are often far more than all the others.
fn top(bins: &[&Vec<u32>]) -> u32 {
    let of = |r: std::ops::Range<usize>| bins.iter().filter_map(|b| b.get(r.clone())?.iter().max()).max().copied().unwrap_or(0);
    match of(1..255) {
        0 => of(0..256).max(1),
        n => n,
    }
}

pub(super) fn chart(x: &Tones, channel: u8) -> Div {
    let t = th();
    let shown: Vec<(Vec<u32>, u32)> = curves(x.bins.len(), channel).into_iter().filter_map(|(i, c)| Some((x.bins.get(i)?.clone(), c))).collect();
    let most = top(&shown.iter().map(|s| &s.0).collect::<Vec<_>>()) as f32;
    div().debug_selector(|| "chart".into()).w_full().h(s(72.0)).rounded(s(t.r_button)).bg(rgb(t.quick)).border_1().border_color(rgb(t.edge)).p(s(2.0)).overflow_hidden().child(canvas(|_, _, _| {}, move |b, _, w, _| {
        for (bins, color) in &shown {
            let at = |i: usize| b.left() + b.size.width * (i as f32 / bins.len() as f32);
            let mut p = PathBuilder::fill();
            p.move_to(b.bottom_left());
            for (i, n) in bins.iter().enumerate() {
                let y = b.bottom() - b.size.height * (*n as f32 / most).min(1.0);
                p.line_to(point(at(i), y));
                p.line_to(point(at(i + 1), y));
            }
            p.line_to(b.bottom_right());
            p.close();
            if let Ok(p) = p.build() {
                w.paint_path(p, rgba(color << 8 | if shown.len() > 1 { 0x90 } else { 0xd0 }));
            }
        }
    }).size_full())
}

#[cfg(test)]
mod tests {
    use super::*;
    use clio_viewer::{Slot, Texture};
    use core::prelude::v1::test;

    #[test]
    fn unreal_comes_before_the_file() {
        let d = tempfile::tempdir().unwrap();
        let root = d.path();
        let put = |n: &str| {
            std::fs::write(root.join(n), "x").unwrap();
            root.join(n)
        };
        let (a, b, ue) = (put("a.png"), put("b.png"), put("ue.png"));
        let tex = |n: &str| Texture { rel: n.into(), abs: String::new() };
        let slot = |n: &str, base, cut| Slot { name: n.into(), base, cut, color: None };
        let info = Info { textures: vec![tex("a.png"), tex("b.png")], slots: vec![slot("A", Some(0), None), slot("B", Some(1), Some(1)), slot("C", Some(1), None), slot("D", None, None)], ..Default::default() };
        let picture = |p: &Path| Some(Coat::Picture(p.into(), 1));
        let near = Near { files: vec![vec![]; 2], coats: vec![picture(&ue), Some(Coat::Color([1, 2, 3])), picture(&ue), picture(&root.join("gone.png"))], places: vec![Some("/Game/A".into()), None, None, None] };
        let s = seek(root, &root.join("m.fbx"), "m.fbx", &info, near);
        // The picture of A is not read for nothing; that of B still cuts holes.
        assert_eq!(s.files(), [None, Some(b), Some(ue.clone()), None]);
        assert_eq!(s.covers, [Some(Cover::Picture(2)), Some(Cover::Color([1, 2, 3])), Some(Cover::Picture(2)), None]);
        let w = s.worn(&info, root);
        assert_eq!((w[0].place.as_deref(), w[0].picture.as_ref().map(|p| p.1.as_str()), w[1].color, w[1].picture.is_none()), (Some("/Game/A"), Some("ue.png"), Some(0x010203), true));
        // Without Unreal it is what the file says.
        let s = seek(root, &root.join("m.fbx"), "m.fbx", &info, Near { files: vec![vec![]; 2], ..Default::default() });
        assert_eq!(s.files()[0], Some(a));
        assert_eq!(s.worn(&info, root)[0].picture.as_ref().map(|p| p.1.as_str()), Some("a.png"));
    }

    #[test]
    fn what_is_drawn_of_a_picture() {
        assert_eq!((curves(4, 0).len(), curves(4, 4)[0].0, curves(3, 4).len(), curves(1, 2)[0].0, curves(3, 2)[0].0), (3, 3, 0, 0, 1));
        let mut b = vec![0; 256];
        (b[0], b[255], b[9]) = (900, 800, 7);
        assert_eq!(top(&[&b]), 7);
        b[9] = 0;
        assert_eq!((top(&[&b]), top(&[])), (900, 1));
        let x = Tones { max: 65535.0, bits: 16, ..Default::default() };
        assert_eq!(tone_range(&x), [(words::RANGE, "0 〜 65535".to_string())]);
        let x = Tones { min: -0.5, max: 12.345, float: true, over: 0.0001, ..Default::default() };
        assert_eq!(tone_range(&x), [(words::RANGE, "-0.500 〜 12.3".to_string()), (words::OVER, "< 0.1%".into())]);
        assert_eq!(tone_facts(&Tones { space: Space::Gamma(2.2), ..Default::default() })[2].1, "ガンマ 2.2");
    }
}
