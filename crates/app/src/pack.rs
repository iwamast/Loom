//! What goes into which channel when channels are packed, under which name, and what is still wrong with it. Only data:
//! the window is in `ui::pack`, and the numbers are in `loom_media::pack`.
use crate::listing::fill;
use crate::ui::words;
use loom_catalog::{EndRow, Ends, Holds, Kind};
use loom_files::fresh::Stamp;
pub use loom_media::pack::{Recipe, Slot, Small, Take};
use loom_media::pack;
use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::sync::Arc;
use unicode_normalization::UnicodeNormalization;

pub const LETTERS: [&str; 4] = ["R", "G", "B", "A"];
pub const SIZES: [u32; 5] = [512, 1024, 2048, 4096, 8192];

#[derive(Clone)]
pub enum Pic {
    Waiting,
    Failed(String),
    Ready(Arc<Small>),
}

pub type Pics = HashMap<PathBuf, Pic>;

/// What a preview is made from, and how large the real one will be.
pub type Sketch = (Vec<Slot<Arc<Small>>>, (u32, u32));

/// One channel of the new picture.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Row {
    pub holds: Holds,
    pub pic: Option<PathBuf>,
    /// None as long as nobody has said which.
    pub take: Option<Take>,
    pub invert: bool,
    /// Without a picture, as it was typed. None for the first value.
    pub value: Option<String>,
}

/// Why a picture is in no row.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Idle {
    Unknown,
    Packed,
    Full,
    NoRow,
    Out,
}

impl Idle {
    pub fn say(self) -> &'static str {
        match self {
            Self::Unknown => words::IDLE_UNKNOWN,
            Self::Packed => words::IDLE_PACKED,
            Self::Full => words::IDLE_FULL,
            Self::NoRow => words::IDLE_NO_ROW,
            Self::Out => words::IDLE_OUT,
        }
    }
}

/// One picture that is to be made.
#[derive(Clone, Debug, PartialEq)]
pub struct Job {
    /// What its pictures have in common.
    pub name: String,
    /// Whether it is to be made, where there are several.
    pub on: bool,
    pub rows: [Row; 4],
    pub alpha: bool,
    pub idle: Vec<(PathBuf, Idle)>,
    /// As the user wrote it.
    pub stem: Option<String>,
    pub dir: Option<PathBuf>,
    /// What is there under this name goes to the recycle bin.
    pub replace: bool,
}

/// Everything in the window that can be taken back.
#[derive(Clone, Debug, PartialEq)]
pub struct Plan {
    /// A line of the table, or none where the user says what is in which channel.
    pub kind: Option<EndRow>,
    /// End of the name where there is no line.
    pub end: String,
    pub jobs: Vec<Job>,
    pub at: usize,
    pub tga: bool,
    pub deep: bool,
    pub long: Option<u32>,
    /// Where pictures from outside of the project go.
    pub here: PathBuf,
    pub root: PathBuf,
}

/// What is on the disk about a new file.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Place {
    pub dir: bool,
    pub there: Option<Stamp>,
    /// With a number, where the name is taken.
    pub other: PathBuf,
}

#[derive(Clone, Debug, PartialEq)]
pub enum State {
    Good,
    /// It can be made with a value instead.
    Lacks(String),
    Bad(String),
    Waiting,
}

/// A mistake: in which row, in short beside it, and as it is said below.
#[derive(Clone, Debug, PartialEq)]
pub struct Wrong {
    pub row: Option<usize>,
    pub short: String,
    pub long: String,
}

pub fn file_name(p: &Path) -> String {
    p.file_name().map_or(String::new(), |n| n.to_string_lossy().into_owned())
}

pub fn is_picture(p: &Path) -> bool {
    Kind::of(&file_name(p)) == Kind::Image
}

/// What the user can choose from.
pub fn kinds(ends: &Ends) -> Vec<EndRow> {
    ends.rows.iter().filter(|r| r.is_packed() && !r.ends.is_empty()).cloned().collect()
}

pub fn holds_text(h: Holds, inverted: bool) -> String {
    if inverted { fill(words::INVERTED, &[&h.name()]) } else { h.name().into() }
}

pub fn title(kind: Option<&EndRow>) -> String {
    let Some(k) = kind else { return words::PACK_FREE.into() };
    let n = if k.channels[3] == Holds::Nothing { 3 } else { 4 };
    fill(words::PACK_KIND, &[&k.ends[0], &(0..n).map(|i| holds_text(k.channels[i], k.inverted[i])).collect::<Vec<_>>().join("・")])
}

/// What one picture is for, by its name.
enum Said {
    One(Holds, bool),
    Many,
    Nothing,
}

fn said(p: &Path, ends: &Ends) -> Said {
    let name = file_name(p);
    let Some(r) = ends.row_of(&name) else { return Said::Nothing };
    let mut all = r.channels.iter().zip(r.inverted).filter(|(h, _)| **h != Holds::Nothing);
    match (all.next(), all.next()) {
        (Some((h, i)), None) => Said::One(*h, i),
        (None, _) => Said::Nothing,
        _ => Said::Many,
    }
}

/// A grey picture says the same in each channel, unless its name says that it is made of several or where in it something is.
fn plain(p: &Path, ends: &Ends) -> bool {
    ends.row_of(&file_name(p)).is_none_or(|r| !r.is_packed() && (r.channels[0] != Holds::Nothing && r.channels[3] == Holds::Nothing || r.channels == [Holds::Nothing; 4]))
}

pub fn number(text: &str) -> Option<f32> {
    let t: String = text.nfkc().collect();
    t.trim().replace(',', ".").parse::<f32>().ok().filter(|v| (0.0..=1.0).contains(v))
}

impl Row {
    fn of(holds: Holds) -> Self {
        Self { holds, ..Self::default() }
    }

    pub fn first_value(&self, n: usize, kind: Option<&EndRow>) -> f32 {
        let v: f32 = match self.holds {
            Holds::Ao | Holds::Roughness | Holds::Opacity | Holds::BaseColor => 1.0,
            Holds::Height | Holds::Normal | Holds::Specular => 0.5,
            Holds::Nothing if n == 3 => 1.0,
            _ => 0.0,
        };
        if kind.is_some_and(|k| k.inverted[n]) { 1.0 - v } else { v }
    }

    pub fn value_text(&self, n: usize, kind: Option<&EndRow>) -> String {
        self.value.clone().unwrap_or_else(|| format!("{:.2}", self.first_value(n, kind)))
    }

    /// Which channel is taken: as the user said, or any of a grey picture.
    pub fn taken(&self, pics: &Pics, ends: &Ends) -> Option<Take> {
        let p = self.pic.as_ref()?;
        self.take.or_else(|| matches!(pics.get(p), Some(Pic::Ready(i)) if i.grey && plain(p, ends)).then_some(Take::R))
    }
}

impl Job {
    fn new(name: String, kind: Option<&EndRow>) -> Self {
        let c = kind.map_or([Holds::Nothing; 4], |k| k.channels);
        Self { name, on: true, rows: c.map(Row::of), alpha: c[3] != Holds::Nothing, idle: vec![], stem: None, dir: None, replace: false }
    }

    /// Red, green, blue, and alpha if there is one.
    pub fn used(&self) -> usize {
        if self.alpha { 4 } else { 3 }
    }

    pub fn pictures(&self) -> impl Iterator<Item = &PathBuf> {
        self.rows[..self.used()].iter().filter_map(|r| r.pic.as_ref())
    }

    fn lay_aside(&mut self, p: PathBuf, why: Idle) {
        self.idle.retain(|i| i.0 != p);
        if !self.rows.iter().any(|r| r.pic.as_ref() == Some(&p)) {
            self.idle.push((p, why));
        }
    }

    fn put(&mut self, n: usize, p: PathBuf, kind: Option<&EndRow>, ends: &Ends) {
        // Turned around for this kind, or turned around in the picture, but not both.
        let other = kind.is_some_and(|k| k.inverted[n]);
        let own = matches!(said(&p, ends), Said::One(h, true) if h == self.rows[n].holds);
        let r = &mut self.rows[n];
        let was = r.pic.replace(p.clone());
        (r.take, r.invert) = (None, other != own);
        self.alpha |= n == 3;
        if let Some(w) = was.filter(|w| *w != p) {
            self.lay_aside(w, Idle::Out);
        }
    }

    /// Pictures that were not let go on a row find theirs by their names.
    fn sort(&mut self, all: Vec<PathBuf>, kind: Option<&EndRow>, ends: &Ends) {
        for p in all {
            let why = match said(&p, ends) {
                Said::Nothing => Idle::Unknown,
                Said::Many => Idle::Packed,
                Said::One(h, _) => match self.rows.iter().position(|r| r.holds == h) {
                    None => Idle::NoRow,
                    Some(n) if self.rows[n].pic.as_ref() == Some(&p) => continue,
                    Some(n) if self.rows[n].pic.is_some() => Idle::Full,
                    Some(n) => {
                        self.idle.retain(|i| i.0 != p);
                        self.put(n, p, kind, ends);
                        continue;
                    }
                },
            };
            self.lay_aside(p, why);
        }
    }

    fn change_kind(&mut self, kind: &EndRow, ends: &Ends) {
        let old = std::mem::replace(&mut self.rows, kind.channels.map(Row::of));
        self.alpha = kind.channels[3] != Holds::Nothing;
        let mut left = vec![];
        for r in old {
            let to = self.rows.iter().position(|o| o.holds == r.holds && r.holds != Holds::Nothing && o.pic.is_none());
            match to {
                Some(n) => self.rows[n] = r,
                None => left.extend(r.pic),
            }
        }
        for p in left {
            self.lay_aside(p, Idle::NoRow);
        }
        // Others may have a place now.
        let again: Vec<PathBuf> = self.idle.iter().filter(|i| i.1 == Idle::NoRow).map(|i| i.0.clone()).collect();
        self.sort(again, Some(kind), ends);
    }

    /// Whether it has a name from a picture.
    pub fn leader_known(&self) -> bool {
        self.leader().is_some()
    }

    /// The picture that gives the new one its name and its place.
    fn leader(&self) -> Option<&PathBuf> {
        self.pictures().next()
    }
}

/// Pictures that are one texture each, if there are several such among them; or else all of them together.
fn groups(all: Vec<PathBuf>, ends: &Ends) -> Vec<(String, Vec<PathBuf>)> {
    let mut v: Vec<(String, Vec<PathBuf>, usize)> = vec![];
    let mut at: HashMap<(PathBuf, String), usize> = HashMap::new();
    for p in &all {
        let name = file_name(p);
        let stem = ends.stem(&name).to_string();
        let i = *at.entry((p.parent().unwrap_or(p).into(), stem.to_lowercase())).or_insert_with(|| {
            v.push((stem, vec![], 0));
            v.len() - 1
        });
        v[i].1.push(p.clone());
        v[i].2 += usize::from(ends.row_of(&name).is_some());
    }
    if v.iter().filter(|g| g.2 > 1).count() < 2 {
        let name = v.first().map_or(String::new(), |g| g.0.clone());
        return vec![(name, all)];
    }
    v.into_iter().map(|g| (g.0, g.1)).collect()
}

impl Plan {
    /// `like`: what is kept of the last one.
    pub fn new(all: Vec<PathBuf>, ends: &Ends, root: PathBuf, here: PathBuf, like: Option<&Plan>) -> Self {
        let kinds = kinds(ends);
        let mut p = Self { kind: None, end: words::PACK_END.into(), jobs: vec![], at: 0, tga: false, deep: false, long: None, here, root };
        if let Some(l) = like {
            (p.tga, p.deep, p.long) = (l.tga, l.deep, l.long);
        }
        let groups = groups(all, ends);
        // The one that has a place for most of them; of equals the one of before, or the first.
        let fits = |k: &EndRow| groups.iter().flat_map(|g| &g.1).filter(|p| matches!(said(p, ends), Said::One(h, _) if k.channels.contains(&h))).count();
        let most = kinds.iter().map(&fits).max().unwrap_or(0);
        let old = like.and_then(|l| l.kind.as_ref()).filter(|k| kinds.contains(k) && fits(k) == most);
        p.kind = old.or(kinds.iter().find(|k| fits(k) == most)).cloned();
        for (name, v) in groups {
            let mut j = Job::new(name, p.kind.as_ref());
            // Colours of a texture have no place in such a picture, and need not be said to have none.
            let one = v.len() == 1;
            let v = v.into_iter().filter(|p| one || !matches!(said(p, ends), Said::One(h, _) if h.is_color())).collect();
            j.sort(v, p.kind.as_ref(), ends);
            p.jobs.push(j);
        }
        p
    }

    pub fn job(&self) -> &Job {
        &self.jobs[self.at]
    }

    pub fn job_mut(&mut self) -> &mut Job {
        &mut self.jobs[self.at]
    }

    pub fn many(&self) -> bool {
        self.jobs.len() > 1
    }

    pub fn put(&mut self, n: usize, p: PathBuf, ends: &Ends) {
        let k = self.kind.clone();
        self.job_mut().put(n, p, k.as_ref(), ends);
    }

    pub fn sort(&mut self, all: Vec<PathBuf>, ends: &Ends) {
        let k = self.kind.clone();
        self.job_mut().sort(all, k.as_ref(), ends);
    }

    /// Picture, channel and whether it is turned around change places; what is in the channels does not.
    pub fn swap(&mut self, a: usize, b: usize) {
        let j = self.job_mut();
        let (x, y) = (j.rows[a].clone(), j.rows[b].clone());
        (j.rows[a].pic, j.rows[a].take, j.rows[a].invert) = (y.pic, y.take, y.invert);
        (j.rows[b].pic, j.rows[b].take, j.rows[b].invert) = (x.pic, x.take, x.invert);
        j.alpha |= (a == 3 || b == 3) && j.rows[3].pic.is_some();
    }

    pub fn clear(&mut self, n: usize) {
        let j = self.job_mut();
        let r = &mut j.rows[n];
        (r.take, r.invert) = (None, false);
        if let Some(p) = r.pic.take() {
            j.lay_aside(p, Idle::Out);
        }
    }

    pub fn choose(&mut self, kind: Option<EndRow>, ends: &Ends) {
        match &kind {
            Some(k) => self.jobs.iter_mut().for_each(|j| j.change_kind(k, ends)),
            None => self.end = self.kind.as_ref().map_or(self.end.clone(), |k| k.ends[0].clone()),
        }
        self.kind = kind;
    }

    pub fn hold(&mut self, n: usize, h: Holds) {
        self.jobs.iter_mut().for_each(|j| j.rows[n].holds = h);
    }

    pub fn ext(&self) -> &'static str {
        if self.tga { "tga" } else { "png" }
    }

    pub fn is_deep(&self) -> bool {
        self.deep && !self.tga
    }

    pub fn stem(&self, j: &Job, ends: &Ends) -> String {
        j.stem.clone().unwrap_or_else(|| {
            let end = self.kind.as_ref().map_or(self.end.as_str(), |k| k.ends[0].as_str());
            j.leader().map_or(String::new(), |p| format!("{}{end}", ends.stem(&file_name(p))))
        })
    }

    pub fn dir(&self, j: &Job) -> PathBuf {
        j.dir.clone().unwrap_or_else(|| match j.leader().and_then(|p| p.parent()) {
            Some(d) if loom_files::win::inside(d, &self.root) || loom_files::win::same(d, &self.root) => d.into(),
            _ => self.here.clone(),
        })
    }

    pub fn target(&self, j: &Job, ends: &Ends) -> PathBuf {
        self.dir(j).join(format!("{}.{}", self.stem(j, ends), self.ext()))
    }

    /// Size of what comes out: as large as the largest, or as it was chosen.
    pub fn size(&self, j: &Job, pics: &Pics) -> Option<(u32, u32)> {
        largest(j, pics).map(|l| self.long.map_or(l, |n| pack::long(l, n)))
    }

    /// One of its pictures is there already under the new name.
    pub fn is_own(&self, to: &Path) -> bool {
        let low = |p: &Path| p.to_string_lossy().replace('/', "\\").to_lowercase();
        let to = low(to);
        self.jobs.iter().flat_map(|j| j.pictures()).any(|p| low(p) == to)
    }

    pub fn wrongs(&self, j: &Job, pics: &Pics, ends: &Ends, place: Option<&Place>) -> Vec<Wrong> {
        let mut v = vec![];
        let whole = largest(j, pics);
        for (n, r) in j.rows[..j.used()].iter().enumerate() {
            let l = LETTERS[n];
            let mut say = |short: String, long: String| v.push(Wrong { row: Some(n), short, long });
            let Some(p) = &r.pic else {
                if number(&r.value_text(n, self.kind.as_ref())).is_none() {
                    say(String::new(), fill(words::PACK_VALUE, &[&l]));
                }
                continue;
            };
            match pics.get(p) {
                Some(Pic::Failed(why)) => say(why.clone(), fill(words::PACK_UNREAD, &[&l])),
                Some(Pic::Ready(i)) => {
                    if whole.is_some_and(|w| !pack::same_shape(i.size, w)) {
                        say(fill(words::PACK_SHAPE_ROW, &[&i.size.0, &i.size.1]), fill(words::PACK_SHAPE, &[&l]));
                    }
                    if r.taken(pics, ends).is_none_or(|t| t == Take::A && !i.alpha) {
                        say(words::PACK_TAKE_ROW.into(), fill(words::PACK_TAKE, &[&l]));
                    }
                }
                _ => {}
            }
        }
        let stem = self.stem(j, ends);
        let mut say = |t: String| v.push(Wrong { row: None, short: String::new(), long: t });
        if !stem.trim().is_empty() {
            if stem.contains(|c: char| r#"<>:"/\|?*"#.contains(c) || c.is_control()) {
                say(words::PACK_NAME.into());
            } else if let Err(e) = loom_files::check_name(&format!("{stem}.{}", self.ext())) {
                say(e);
            }
        }
        if place.is_some_and(|p| !p.dir) && j.leader().is_some() {
            say(words::PACK_NO_FOLDER.into());
        }
        v
    }

    pub fn state(&self, j: &Job, pics: &Pics, ends: &Ends, place: Option<&Place>) -> State {
        if let Some(w) = self.wrongs(j, pics, ends, place).into_iter().next() {
            return State::Bad(if w.short.is_empty() || w.row.is_none() { w.long } else { w.short });
        }
        if j.leader().is_none() {
            return State::Bad(words::PACK_NO_PICTURES.into());
        }
        if self.stem(j, ends).trim().is_empty() {
            return State::Bad(words::PACK_NO_NAME.into());
        }
        if j.pictures().any(|p| !matches!(pics.get(p), Some(Pic::Ready(_)))) {
            return State::Waiting;
        }
        let lacks: Vec<&str> = j.rows[..j.used()].iter().filter(|r| r.pic.is_none() && r.holds != Holds::Nothing).map(|r| r.holds.name()).collect();
        if lacks.is_empty() { State::Good } else { State::Lacks(fill(words::PACK_LACKS, &[&lacks.join("・")])) }
    }

    /// Some of it has more steps than will be kept.
    pub fn loses(&self, j: &Job, pics: &Pics) -> bool {
        !self.is_deep() && j.pictures().any(|p| matches!(pics.get(p), Some(Pic::Ready(i)) if i.bits > 8))
    }

    pub fn recipe(&self, j: &Job, pics: &Pics, ends: &Ends) -> Option<Recipe> {
        let slots = j.rows[..j.used()].iter().enumerate().map(|(n, r)| Some(match &r.pic {
            Some(p) => Slot::From { of: p.clone(), take: r.taken(pics, ends)?, invert: r.invert },
            None => Slot::Value(number(&r.value_text(n, self.kind.as_ref()))?),
        })).collect::<Option<_>>()?;
        Some(Recipe { slots, long: self.long, deep: self.is_deep(), tga: self.tga })
    }

    /// What can be seen of it by now: where something is missing, the channel is black.
    pub fn sketch(&self, j: &Job, pics: &Pics, ends: &Ends) -> Option<Sketch> {
        let size = self.size(j, pics)?;
        let slots = j.rows[..j.used()].iter().enumerate().map(|(n, r)| match &r.pic {
            None => Slot::Value(number(&r.value_text(n, self.kind.as_ref())).unwrap_or(0.0)),
            Some(p) => match (pics.get(p), r.taken(pics, ends)) {
                (Some(Pic::Ready(i)), Some(take)) => Slot::From { of: i.clone(), take, invert: r.invert },
                _ => Slot::Value(0.0),
            },
        }).collect();
        Some((slots, size))
    }
}

fn largest(j: &Job, pics: &Pics) -> Option<(u32, u32)> {
    pack::largest(j.pictures().filter_map(|p| if let Some(Pic::Ready(i)) = pics.get(p) { Some(i.size) } else { None }))
}

#[cfg(test)]
mod tests {
    use super::*;
    use image::{ImageBuffer, Luma, Rgb};

    fn plan(names: &[&str]) -> Plan {
        Plan::new(names.iter().map(PathBuf::from).collect(), &Ends::default(), r"C:\P".into(), r"C:\P\Here".into(), None)
    }

    fn seen(j: &Job) -> [Option<String>; 4] {
        [0, 1, 2, 3].map(|n| j.rows[n].pic.as_deref().map(file_name))
    }

    fn idle(j: &Job) -> Vec<(String, Idle)> {
        j.idle.iter().map(|i| (file_name(&i.0), i.1)).collect()
    }

    fn some(v: [&str; 4]) -> [Option<String>; 4] {
        v.map(|s| (!s.is_empty()).then(|| s.to_string()))
    }

    #[test]
    fn pictures_find_their_rows() {
        let e = Ends::default();
        let p = plan(&[r"C:\P\A\T_AO.png", r"C:\P\A\T_Roughness.png", r"C:\P\A\T_Metallic.png", r"C:\P\A\T_Height.png", r"C:\P\A\T_BaseColor.png"]);
        assert_eq!((title(p.kind.as_ref()), seen(p.job())), ("_ORM（AO・Roughness・Metallic）".into(), some(["T_AO.png", "T_Roughness.png", "T_Metallic.png", ""])));
        assert_eq!(idle(p.job()), [("T_Height.png".into(), Idle::NoRow)]);
        assert_eq!(p.target(p.job(), &e), PathBuf::from(r"C:\P\A\T_ORM.png"));
        // Another kind: what has the same in it moves along, and what had no place may have one.
        let mut p = p;
        p.job_mut().rows[1].invert = true;
        p.choose(Some(kinds(&e)[1].clone()), &e);
        assert_eq!((seen(p.job()), p.job().rows[1].invert), (some(["T_AO.png", "T_Roughness.png", "T_Height.png", ""]), true));
        assert_eq!((idle(p.job()), p.stem(p.job(), &e)), (vec![("T_Metallic.png".into(), Idle::NoRow)], "T_ORH".into()));
        // With these, that kind is the first.
        assert_eq!(plan(&["T_AO.png", "T_Height.png"]).kind, Some(kinds(&e)[1].clone()));
        // No order of ones own, and then one.
        p.choose(None, &e);
        assert_eq!((p.stem(p.job(), &e), seen(p.job())), ("T_ORH".into(), some(["T_AO.png", "T_Roughness.png", "T_Height.png", ""])));
        (p.end, p.tga) = ("_X".into(), true);
        p.hold(2, Holds::Metallic);
        assert_eq!(p.target(p.job(), &e), PathBuf::from(r"C:\P\A\T_X.tga"));
    }

    #[test]
    fn what_is_not_in_a_row() {
        let e = Ends::default();
        let p = plan(&[r"C:\P\T_ORM.png", r"C:\P\Mask1.png", r"C:\P\T_AO.png", r"C:\P\U_AO.png"]);
        assert_eq!(seen(p.job()), some(["T_AO.png", "", "", ""]));
        assert_eq!(idle(p.job()), [("T_ORM.png".into(), Idle::Packed), ("Mask1.png".into(), Idle::Unknown), ("U_AO.png".into(), Idle::Full)]);
        let mut p = p;
        // The one of before is laid aside; a picture from there stays there for other rows.
        p.put(0, r"C:\P\T_ORM.png".into(), &e);
        p.put(1, r"C:\P\T_ORM.png".into(), &e);
        assert_eq!(seen(p.job()), some(["T_ORM.png", "T_ORM.png", "", ""]));
        assert_eq!(idle(p.job()).len(), 4);
        assert!(idle(p.job()).contains(&("T_AO.png".into(), Idle::Out)) && idle(p.job()).contains(&("T_ORM.png".into(), Idle::Packed)));
        // It turns alpha on.
        assert_eq!(p.job().used(), 3);
        p.job_mut().rows[1].take = Some(Take::B);
        p.swap(1, 3);
        assert_eq!((seen(p.job()), p.job().used(), p.job().rows[3].take, p.job().rows[3].holds), (some(["T_ORM.png", "", "", "T_ORM.png"]), 4, Some(Take::B), Holds::Nothing));
        p.clear(0);
        assert_eq!(p.stem(p.job(), &e), "T_ORM");
        assert_eq!(seen(p.job()), some(["", "", "", "T_ORM.png"]));
    }

    #[test]
    fn names_and_places() {
        let e = Ends::default();
        let mut p = plan(&[]);
        assert_eq!((p.stem(p.job(), &e), p.jobs.len(), p.job().pictures().count()), (String::new(), 1, 0));
        p.put(2, r"D:\Away\RockMask.png".into(), &e);
        // From elsewhere: to the folder that is open.
        assert_eq!(p.target(p.job(), &e), PathBuf::from(r"C:\P\Here\RockMask_ORM.png"));
        // Green goes before blue, and red before green.
        p.put(1, r"C:\P\B\T_Roughness.png".into(), &e);
        assert_eq!(p.target(p.job(), &e), PathBuf::from(r"C:\P\B\T_ORM.png"));
        p.put(0, r"C:\P\S_ORM.png".into(), &e);
        assert_eq!(p.target(p.job(), &e), PathBuf::from(r"C:\P\S_ORM.png"));
        assert!(p.is_own(Path::new(r"c:\p\s_orm.png")) && !p.is_own(Path::new(r"C:\P\S_ORM_1.png")));
        // What the user wrote stays.
        (p.job_mut().stem, p.job_mut().dir) = (Some("Mine".into()), Some(r"E:\X".into()));
        p.put(0, r"C:\P\Q_AO.png".into(), &e);
        assert_eq!(p.target(p.job(), &e), PathBuf::from(r"E:\X\Mine.png"));
    }

    #[test]
    fn several_textures() {
        let e = Ends::default();
        let p = plan(&[r"C:\P\A\T_AO.png", r"C:\P\A\T_Roughness.png", r"C:\P\A\T_Metallic.png", r"C:\P\B\T_AO.png", r"C:\P\B\T_Roughness.png", r"C:\P\A\U_Normal.png", r"C:\P\A\U_ORM.png"]);
        assert_eq!(p.jobs.iter().map(|j| (j.name.clone(), p.dir(j).to_string_lossy().into_owned())).collect::<Vec<_>>(), [("T".into(), r"C:\P\A".into()), ("T".into(), r"C:\P\B".into()), ("U".to_string(), r"C:\P\Here".to_string())]);
        assert_eq!(idle(&p.jobs[2]), [("U_ORM.png".into(), Idle::Packed)]);
        assert_eq!(p.state(&p.jobs[2], &Pics::new(), &e, None), State::Bad(words::PACK_NO_PICTURES.into()));
        // Single pictures with other names are for one.
        assert_eq!(plan(&["A_AO.png", "B_Roughness.png", "C_Metallic.png"]).jobs.len(), 1);
    }

    #[test]
    fn what_is_wrong() {
        let e = Ends::default();
        let d = tempfile::tempdir().unwrap();
        let at = |n: &str| d.path().join(n);
        ImageBuffer::from_pixel(8, 4, Luma([9u8])).save(at("T_AO.png")).unwrap();
        ImageBuffer::from_pixel(8, 4, Luma([900u16])).save(at("T_Roughness.png")).unwrap();
        ImageBuffer::from_pixel(8, 8, Luma([9u8])).save(at("T_Metallic.png")).unwrap();
        ImageBuffer::from_pixel(8, 4, Luma([9u8])).save(at("S_ORM.png")).unwrap();
        ImageBuffer::from_pixel(8, 4, Rgb([9u8, 8, 7])).save(at("Color.png")).unwrap();
        let mut pics: Pics = ["T_AO.png", "T_Roughness.png", "T_Metallic.png", "S_ORM.png", "Color.png"].iter().map(|n| (at(n), Pic::Ready(Arc::new(Small::read(&at(n), 64).unwrap())))).collect();
        let mut p = Plan::new(vec![at("T_AO.png"), at("T_Roughness.png")], &e, d.path().into(), d.path().into(), None);
        let long = |p: &Plan, pics: &Pics| p.wrongs(p.job(), pics, &e, None).into_iter().map(|w| w.long).collect::<Vec<_>>();
        // A grey one needs no word about its channel, and a value is there for what is missing.
        assert_eq!((long(&p, &pics), p.state(p.job(), &pics, &e, None)), (vec![], State::Lacks("Metallic なし".into())));
        let r = p.recipe(p.job(), &pics, &e).unwrap();
        assert_eq!(r.slots, [Slot::From { of: at("T_AO.png"), take: Take::R, invert: false }, Slot::From { of: at("T_Roughness.png"), take: Take::R, invert: false }, Slot::Value(0.0)]);
        assert!(p.loses(p.job(), &pics));
        p.deep = true;
        assert!(!p.loses(p.job(), &pics));
        p.tga = true;
        assert!(p.loses(p.job(), &pics) && !p.recipe(p.job(), &pics, &e).unwrap().deep);
        // Another shape.
        p.sort(vec![at("T_Metallic.png")], &e);
        assert_eq!(long(&p, &pics).len(), 1);
        p.clear(2);
        // Nobody guesses which channel of a colour, nor of a picture that is packed by its name even if it is grey.
        for n in ["Color.png", "S_ORM.png"] {
            p.put(2, at(n), &e);
            assert_eq!((long(&p, &pics), p.recipe(p.job(), &pics, &e)), (vec!["B：チャンネルを選んでください".into()], None), "{n}");
        }
        p.job_mut().rows[2].take = Some(Take::A);
        assert_eq!(long(&p, &pics).len(), 1);
        p.job_mut().rows[2].take = Some(Take::G);
        assert_eq!((long(&p, &pics), p.state(p.job(), &pics, &e, None)), (vec![], State::Good));
        p.clear(2);
        for (t, good) in [("0.25", true), ("０．５", true), ("1", true), ("1.5", false), ("x", false), ("", false)] {
            p.job_mut().rows[2].value = Some(t.into());
            assert_eq!(long(&p, &pics).is_empty(), good, "{t}");
        }
        p.job_mut().rows[2].value = None;
        pics.insert(at("T_AO.png"), Pic::Failed("why".into()));
        assert_eq!(long(&p, &pics), ["R：画像を読めません"]);
        pics.insert(at("T_AO.png"), Pic::Waiting);
        assert_eq!(p.state(p.job(), &pics, &e, None), State::Waiting);
        p.job_mut().stem = Some("a?b".into());
        assert_eq!(p.wrongs(p.job(), &pics, &e, Some(&Place::default())).iter().map(|w| w.long.as_str()).collect::<Vec<_>>(), [words::PACK_NAME, words::PACK_NO_FOLDER]);
        p.job_mut().stem = Some(" ".into());
        assert_eq!((long(&p, &pics), p.state(p.job(), &pics, &e, None)), (vec![], State::Bad(words::PACK_NO_NAME.into())));
    }

    #[test]
    fn turned_around() {
        // Smoothness in a file of its own, and a kind that wants smoothness.
        let mut rows = loom_catalog::first_table();
        let mut row = |e: &str, c: [Holds; 4], i: [bool; 4]| rows.push(EndRow { ends: vec![e.into()], channels: c, inverted: i, opengl: false });
        let no = Holds::Nothing;
        row("_Smoothness", [Holds::Roughness, no, no, no], [true, false, false, false]);
        row("_MOS", [Holds::Metallic, Holds::Ao, Holds::Roughness, no], [false, false, true, false]);
        let e = Ends::new(rows);
        let of = |n: &str, k: usize| {
            let mut p = Plan::new(vec![], &e, r"C:\P".into(), r"C:\P".into(), None);
            p.choose(Some(kinds(&e)[k].clone()), &e);
            p.sort(vec![n.into()], &e);
            p.job().rows.iter().find(|r| r.pic.is_some()).unwrap().invert
        };
        assert_eq!([of("T_Smoothness.png", 0), of("T_Smoothness.png", 2), of("T_Roughness.png", 0), of("T_Roughness.png", 2)], [true, false, false, true]);
        let mut p = Plan::new(vec![], &e, r"C:\P".into(), r"C:\P".into(), None);
        p.choose(Some(kinds(&e)[2].clone()), &e);
        assert_eq!((title(p.kind.as_ref()), p.job().rows[2].value_text(2, p.kind.as_ref())), ("_MOS（Metallic・AO・Roughness（反転））".into(), "0.00".into()));
        assert_eq!([Holds::Ao, Holds::Roughness, Holds::Metallic, Holds::Height, Holds::Opacity].map(|h| Row::of(h).first_value(0, None)), [1.0, 1.0, 0.0, 0.5, 1.0]);
    }
}
