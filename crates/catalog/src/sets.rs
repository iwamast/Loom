//! Pictures that belong to one texture, told by the ends of their names. A table says what each end means.
use crate::{Entry, Kind};
use serde::{Deserialize, Serialize};
use std::collections::HashMap;
use std::collections::hash_map::Entry as Slot;
use std::hash::{Hash, Hasher};

/// What one channel holds.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Holds {
    BaseColor,
    Normal,
    Emissive,
    Roughness,
    Metallic,
    Ao,
    Height,
    Opacity,
    Specular,
    /// Not used, and whatever a later version may know.
    #[default]
    #[serde(other)]
    Nothing,
}

impl Holds {
    pub const ALL: [Self; 10] = [Self::Nothing, Self::BaseColor, Self::Normal, Self::Emissive, Self::Roughness, Self::Metallic, Self::Ao, Self::Height, Self::Opacity, Self::Specular];

    /// It takes red, green and blue together.
    pub fn is_color(self) -> bool {
        matches!(self, Self::BaseColor | Self::Normal | Self::Emissive)
    }

    pub fn name(self) -> &'static str {
        match self {
            Self::BaseColor => "BaseColor",
            Self::Normal => "Normal",
            Self::Emissive => "Emissive",
            Self::Roughness => "Roughness",
            Self::Metallic => "Metallic",
            Self::Ao => "AO",
            Self::Height => "Height",
            Self::Opacity => "Opacity",
            Self::Specular => "Specular",
            Self::Nothing => "—",
        }
    }
}

/// One line of the table: ends of names, and what is in the pictures that have one of them.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct EndRow {
    /// With the sign before them: `_Normal`.
    pub ends: Vec<String>,
    /// Red, green, blue, alpha. With a colour in red, green and blue say nothing.
    pub channels: [Holds; 4],
    /// Those that are the other way round, such as smoothness for roughness.
    #[serde(skip_serializing_if = "none")]
    pub inverted: [bool; 4],
    /// Green of a normal map points up, as in OpenGL, and not down as in DirectX.
    #[serde(skip_serializing_if = "std::ops::Not::not")]
    pub opengl: bool,
}

fn none(v: &[bool; 4]) -> bool {
    *v == [false; 4]
}

impl EndRow {
    fn new(ends: &str, channels: &[Holds]) -> Self {
        let mut c = [Holds::Nothing; 4];
        c[..channels.len()].copy_from_slice(channels);
        Self { ends: ends.split(' ').map(Into::into).collect(), channels: c, ..Self::default() }
    }

    /// What red, green and blue are together, if they are one thing.
    pub fn color(&self) -> Option<Holds> {
        Some(self.channels[0]).filter(|c| c.is_color())
    }

    /// For a picture that nothing is said about.
    pub fn plain() -> Self {
        Self { ends: vec![], ..Self::new("", &[Holds::BaseColor]) }
    }

    /// Says what is in a channel. A colour takes three of them, and what goes for the old content does not for the new.
    pub fn hold(&mut self, channel: usize, h: Holds) {
        let was = self.color().is_some();
        self.channels[channel] = h;
        if h.is_color() || was && channel == 0 {
            (self.channels[1], self.channels[2]) = (Holds::Nothing, Holds::Nothing);
        }
        if h.is_color() {
            self.inverted[..3].fill(false);
        }
        if h == Holds::Nothing {
            self.inverted[channel] = false;
        }
        self.opengl &= self.color() == Some(Holds::Normal);
    }

    /// The same is in the pictures, whatever the ends are.
    pub fn says(&self, o: &Self) -> bool {
        (self.channels, self.inverted, self.opengl) == (o.channels, o.inverted, o.opengl)
    }

    /// How many channels of a picture are in use.
    fn width(&self) -> usize {
        self.channels.iter().map(|c| if c.is_color() { 3 } else { usize::from(*c != Holds::Nothing) }).sum()
    }

    /// Several things in one picture.
    pub fn is_packed(&self) -> bool {
        self.color().is_none() && self.channels.iter().filter(|c| **c != Holds::Nothing).count() > 1
    }

    /// What such a picture is called in its set.
    pub fn role(&self) -> String {
        match (self.color(), self.is_packed()) {
            (Some(Holds::Normal), _) => format!("Normal {}", if self.opengl { "GL" } else { "DX" }),
            (Some(c), _) => c.name().into(),
            (_, false) if self.channels != [Holds::Nothing; 4] => self.channels.iter().find(|c| **c != Holds::Nothing).unwrap().name().into(),
            _ => self.ends.first().map_or(String::new(), |e| e.trim_start_matches(is_sign).into()),
        }
    }

    /// What is in the channels, for those of which that has to be said.
    pub fn contents(&self) -> Vec<(&'static str, Holds, bool)> {
        if !self.is_packed() {
            return vec![];
        }
        ["R", "G", "B", "A"].into_iter().zip(self.channels).zip(self.inverted).filter(|((_, c), _)| *c != Holds::Nothing).map(|((n, c), i)| (n, c, i)).collect()
    }

    fn rank(&self) -> u8 {
        match self.color() {
            Some(Holds::BaseColor) => 0,
            Some(Holds::Normal) => 1 + u8::from(self.opengl),
            None if self.is_packed() => 3,
            _ => 4,
        }
    }
}

pub fn first_table() -> Vec<EndRow> {
    use Holds::*;
    vec![
        EndRow::new("_BaseColor _Base_Color _Albedo _Diffuse _Diff _Color _Col _BC _D", &[BaseColor]),
        EndRow::new("_Normal _Normal_DX _NormalDX _Nor _Nrm _N", &[Normal]),
        EndRow { opengl: true, ..EndRow::new("_Normal_GL _NormalGL", &[Normal]) },
        EndRow::new("_ORM _OcclusionRoughnessMetallic", &[Ao, Roughness, Metallic]),
        EndRow::new("_ORH", &[Ao, Roughness, Height]),
        EndRow::new("_Roughness _Rough _R", &[Roughness]),
        EndRow::new("_Metallic _Metalness _Metal _M", &[Metallic]),
        EndRow::new("_AO _Occlusion _AmbientOcclusion _Ambient_Occlusion", &[Ao]),
        EndRow::new("_Height _Disp _Displacement _H", &[Height]),
        EndRow::new("_Emissive _Emission _E", &[Emissive]),
        EndRow::new("_Opacity _Alpha _Mask", &[Opacity]),
        EndRow::new("_Specular _Spec", &[Specular]),
    ]
}

fn is_sign(c: char) -> bool {
    "_-. ".contains(c)
}

/// The ends in a text with commas between them. One without a sign before it gets `_`, or `ORM` would also be the end of `Storm`.
pub fn read_ends(text: &str) -> Vec<String> {
    let mut out: Vec<String> = vec![];
    for w in text.split([',', '、', '，', ';']) {
        let w: String = w.trim().chars().filter(|c| !c.is_control() && !r#"\/:*?"<>|"#.contains(*c)).collect();
        if w.trim_start_matches(is_sign).is_empty() {
            continue;
        }
        let w = if w.starts_with(is_sign) { w } else { format!("_{w}") };
        if !out.iter().any(|o| o.eq_ignore_ascii_case(&w)) {
            out.push(w);
        }
    }
    out
}

/// Ends that are in more than one line, in small letters.
pub fn doubled(rows: &[EndRow]) -> Vec<String> {
    let mut seen: HashMap<String, usize> = HashMap::new();
    let mut out = vec![];
    for (n, e) in rows.iter().enumerate().flat_map(|(n, r)| r.ends.iter().map(move |e| (n, e.to_ascii_lowercase()))) {
        if *seen.entry(e.clone()).or_insert(n) != n && !out.contains(&e) {
            out.push(e);
        }
    }
    out
}

/// The table with a rule for one end, which leaves the line where it was. The other ends of that line keep their rule.
pub fn with_end(rows: &[EndRow], end: &str, what: &EndRow) -> Vec<EndRow> {
    let (mut out, mut place) = (vec![], None);
    for r in rows {
        let mut r = r.clone();
        let n = r.ends.len();
        r.ends.retain(|e| !e.eq_ignore_ascii_case(end));
        let had = r.ends.len() < n;
        if !r.ends.is_empty() {
            out.push(r);
        }
        if had {
            place = Some(out.len());
        }
    }
    match out.iter_mut().find(|r| r.says(what)) {
        Some(r) => r.ends.push(end.into()),
        None => out.insert(place.unwrap_or(out.len()), EndRow { ends: vec![end.into()], ..what.clone() }),
    }
    out
}

/// Where something on a surface comes from.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Source {
    /// Which of the pictures.
    pub at: usize,
    pub channel: usize,
}

/// Which of the pictures of one texture each thing is taken from: the one with the fewest channels in use, as one that is
/// made for it alone knows best, and of normals that for DirectX. `own`: the one that the material names itself.
/// `chosen`: somebody has said by hand that this is in it, which decides between equals.
pub fn sources(rows: &[EndRow], own: Option<usize>, chosen: impl Fn(usize, Holds) -> bool) -> HashMap<Holds, Source> {
    Holds::ALL.into_iter().filter(|h| *h != Holds::Nothing).filter_map(|h| {
        let all = rows.iter().enumerate().filter_map(|(at, r)| Some(Source { at, channel: r.channels.iter().position(|c| *c == h)? }));
        let best = all.min_by_key(|x| {
            let (r, by_hand) = (&rows[x.at], chosen(x.at, h));
            match h {
                Holds::BaseColor => (!by_hand, usize::from(own != Some(x.at)), r.width() == 3, x.at),
                Holds::Normal => (r.opengl, r.width(), !by_hand, x.at),
                _ => (false, r.width(), !by_hand, x.at),
            }
        })?;
        Some((h, best))
    }).collect()
}

/// The pictures of a texture, and those that seem to belong to it but have an end that the table does not know.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Kin {
    pub parts: Vec<Part>,
    pub strays: Vec<Part>,
}

/// The table, made ready to be asked for thousands of names.
#[derive(Clone, Debug)]
pub struct Ends {
    pub rows: Vec<EndRow>,
    /// By the end in small letters: its line, and its number among all ends.
    of: HashMap<String, (u16, u16)>,
    longest: usize,
}

/// A picture in a set.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Part {
    /// Where it is in the list that was looked at.
    pub at: usize,
    /// Its line in the table. None for one without an end, which is taken for the base color.
    pub row: Option<u16>,
    /// Length of what the names have in common, from the start of the path.
    pub common: usize,
}

/// A path without regard to capitals.
#[derive(Clone, Copy)]
struct Key<'a>(&'a str);

impl PartialEq for Key<'_> {
    fn eq(&self, o: &Self) -> bool {
        self.0.eq_ignore_ascii_case(o.0)
    }
}

impl Eq for Key<'_> {}

impl Hash for Key<'_> {
    fn hash<H: Hasher>(&self, h: &mut H) {
        h.write_u64(self.0.bytes().fold(0xcbf2_9ce4_8422_2325, |x, b| (x ^ u64::from(b.to_ascii_lowercase())).wrapping_mul(0x100_0000_01b3)));
    }
}

/// `s`, in small letters, without a resolution at its end: `_2k`, `_4k-png`.
fn without_size(s: &str) -> usize {
    let b = s.as_bytes();
    let k = match s.rfind('-') {
        Some(i) if ["png", "jpg", "jpeg", "exr", "tga", "tif", "tiff", "hdr"].contains(&&s[i + 1..]) => i,
        _ => s.len(),
    };
    if k == 0 || b[k - 1] != b'k' {
        return s.len();
    }
    let digits = b[..k - 1].iter().rev().take_while(|c| c.is_ascii_digit()).count();
    let from = k - 1 - digits;
    if (1..=2).contains(&digits) && from > 1 && is_sign(b[from - 1] as char) { from - 1 } else { s.len() }
}

impl Default for Ends {
    fn default() -> Self {
        Self::new(first_table())
    }
}

impl Ends {
    pub fn new(rows: Vec<EndRow>) -> Self {
        let mut of = HashMap::new();
        for (n, r) in rows.iter().enumerate() {
            for e in &r.ends {
                let id = of.len() as u16;
                of.entry(e.to_ascii_lowercase()).or_insert((n as u16, id));
            }
        }
        Self { longest: of.keys().map(String::len).max().unwrap_or(0), of, rows }
    }

    pub fn row(&self, p: Option<u16>) -> Option<&EndRow> {
        self.rows.get(p? as usize)
    }

    pub fn role(&self, p: Option<u16>) -> String {
        self.row(p).map_or(Holds::BaseColor.name().into(), EndRow::role)
    }

    /// Length of a name without its end, and which end that is. `low` is only room to work in.
    fn split(&self, name: &str, low: &mut String) -> (usize, Option<(u16, u16)>) {
        low.clear();
        low.push_str(name.rsplit_once('.').map_or(name, |n| n.0));
        low.make_ascii_lowercase();
        let stem = &low[..without_size(low)];
        // The longest one comes first.
        for (i, _) in stem.char_indices().filter(|(i, c)| *i > 0 && stem.len() - i <= self.longest && is_sign(*c)) {
            if let Some(e) = self.of.get(&stem[i..]) {
                return (without_size(&stem[..i]), Some(*e));
            }
        }
        (stem.len(), None)
    }

    pub fn row_of(&self, name: &str) -> Option<&EndRow> {
        self.row(self.split(name, &mut String::new()).1.map(|e| e.0))
    }

    /// A name without what says what is in the picture, and without what it is a file of. All of it if the table does not
    /// know its end.
    pub fn stem<'a>(&self, name: &'a str) -> &'a str {
        let (len, end) = self.split(name, &mut String::new());
        if end.is_some() { &name[..len] } else { name.rsplit_once('.').map_or(name, |n| n.0) }
    }

    /// The sets among files, each with its pictures in the order in which they are shown.
    pub fn sets(&self, all: &[&Entry]) -> Vec<Vec<Part>> {
        let mut low = String::new();
        let mut at: HashMap<Key, usize> = HashMap::new();
        let mut found: Vec<Vec<(Part, Option<u16>)>> = vec![];
        let mut bare = vec![];
        for (n, e) in all.iter().enumerate().filter(|(_, e)| e.kind == Kind::Image) {
            let name = e.name();
            let (len, end) = self.split(name, &mut low);
            let common = e.rel.len() - name.len() + len;
            let key = Key(&e.rel[..common]);
            let Some((row, end)) = end else {
                bare.push((key, Part { at: n, row: None, common }));
                continue;
            };
            let i = match at.entry(key) {
                Slot::Occupied(o) => *o.get(),
                Slot::Vacant(v) => {
                    found.push(vec![]);
                    *v.insert(found.len() - 1)
                }
            };
            found[i].push((Part { at: n, row: Some(row), common }, Some(end)));
        }
        for (key, p) in bare {
            if let Some(i) = at.get(&key) {
                found[*i].push((p, None));
            }
        }
        // One letter alone says little: `Door_R` may be the right one.
        let short: Vec<bool> = {
            let mut v = vec![false; self.of.len() + 1];
            self.of.iter().for_each(|(e, (_, id))| v[*id as usize] = e.chars().count() == 2);
            v
        };
        let mut out = vec![];
        for mut v in found {
            let ends = || v.iter().filter_map(|p| p.1);
            let first = ends().next();
            if !ends().any(|e| !short[e as usize] || Some(e) != first) {
                continue;
            }
            let colored = v.iter().any(|p| self.row(p.0.row).is_some_and(|r| r.color() == Some(Holds::BaseColor)));
            if colored || v.iter().filter(|p| p.1.is_none()).count() > 1 {
                v.retain(|p| p.1.is_some());
            }
            if v.len() < 2 {
                continue;
            }
            let mut v: Vec<Part> = v.into_iter().map(|p| p.0).collect();
            v.sort_by_key(|p| (self.row(p.row).map_or(0, EndRow::rank), p.row, &all[p.at].rel));
            out.push(v);
        }
        out
    }

    /// Whether an alpha channel in a picture of that name says what can be seen, as far as the table knows: in a packed
    /// one it is something else.
    pub fn see_through(&self, name: &str) -> bool {
        self.row_of(name).is_none_or(|r| match r.channels[3] {
            Holds::Opacity => true,
            Holds::Nothing => matches!(r.color(), Some(Holds::BaseColor | Holds::Emissive)),
            _ => false,
        })
    }

    /// For each picture with a base color, by its number, where what cuts holes into it is, and whether that is the other
    /// way round. What is only online is as if it were not there.
    pub fn cuts(&self, all: &[&Entry]) -> Vec<(usize, Source, bool)> {
        let sets = self.sets(all);
        let mut grouped = vec![false; all.len()];
        sets.iter().flatten().for_each(|p| grouped[p.at] = true);
        let alone = (0..all.len()).filter(|n| !grouped[*n] && all[*n].kind == Kind::Image).filter_map(|n| {
            let r = self.row_of(all[n].name()).filter(|r| r.color() == Some(Holds::BaseColor) && r.channels[3] == Holds::Opacity)?;
            Some((n, Source { at: n, channel: 3 }, r.inverted[3]))
        });
        let mut out: Vec<_> = alone.collect();
        for v in &sets {
            let rows: Vec<EndRow> = v.iter().map(|p| if all[p.at].online { EndRow::default() } else { self.row(p.row).cloned().unwrap_or_else(EndRow::plain) }).collect();
            let Some(x) = sources(&rows, None, |_, _| false).remove(&Holds::Opacity) else { continue };
            let by = (Source { at: v[x.at].at, ..x }, rows[x.at].inverted[x.channel]);
            out.extend(v.iter().zip(&rows).filter(|(_, r)| r.color() == Some(Holds::BaseColor)).map(|(p, _)| (p.at, by.0, by.1)));
        }
        out
    }

    /// Where the end of a name begins and stops, without a resolution behind it, if the table knows that end.
    pub fn end_of<'a>(&self, name: &'a str) -> Option<&'a str> {
        let mut low = String::new();
        let (_, id) = self.split(name, &mut low);
        let stem = &name[..without_size(&low)];
        let id = id?.1;
        stem.char_indices().filter(|(i, c)| *i > 0 && is_sign(*c)).map(|(i, _)| &stem[i..]).find(|e| self.of.get(&e.to_ascii_lowercase()).is_some_and(|x| x.1 == id))
    }

    /// What is with the picture `own` of a folder. `all`: everything in that folder.
    pub fn kin(&self, all: &[&Entry], own: usize) -> Kin {
        let mut low = String::new();
        let mut look = |e: &Entry| {
            let (len, end) = self.split(e.name(), &mut low);
            (e.rel.len() - e.name().len() + len, end.map(|e| e.0))
        };
        let sets = self.sets(all);
        let parts = sets.into_iter().find(|v| v.iter().any(|p| p.at == own)).unwrap_or_else(|| {
            let (common, row) = look(all[own]);
            vec![Part { at: own, row, common }]
        });
        let base = &all[own].rel[..parts.iter().find(|p| p.at == own).unwrap().common];
        let seen: Vec<(usize, usize, Option<u16>)> = all.iter().enumerate().filter(|(_, e)| e.kind == Kind::Image).map(|(n, e)| { let (len, row) = look(e); (n, len, row) }).collect();
        // It begins with that name, and goes on with another word.
        let under = |rel: &str, base: &str| rel.get(..base.len()).is_some_and(|x| x.eq_ignore_ascii_case(base)) && rel[base.len()..].starts_with(is_sign);
        let strays = seen.iter().filter(|(n, len, row)| row.is_none() && *n != own && !parts.iter().any(|p| p.at == *n) && under(&all[*n].rel[..*len], base)).filter(|(n, len, _)| {
            let rel = &all[*n].rel[..*len];
            // A number makes it another texture, and so does a longer name that others share.
            let word = rel[base.len()..].trim_start_matches(is_sign).split(is_sign).next().unwrap_or("");
            word.chars().any(|c| !c.is_ascii_digit()) && !seen.iter().any(|(m, l, r)| r.is_some() && *l > base.len() && {
                let other = &all[*m].rel[..*l];
                other.eq_ignore_ascii_case(rel) || under(rel, other)
            })
        }).map(|(n, _, _)| Part { at: *n, row: None, common: base.len() }).collect();
        Kin { parts, strays }
    }

    /// The pictures on top of the pile, the first one in front. Of two that say the same about normals one is enough.
    pub fn pile(&self, parts: impl Iterator<Item = Option<u16>> + Clone) -> Vec<usize> {
        let normal = |p: Option<u16>, gl: bool| self.row(p).is_some_and(|r| r.color() == Some(Holds::Normal) && r.opengl == gl);
        let dx = parts.clone().any(|p| normal(p, false));
        parts.enumerate().filter(|(_, p)| !(dx && normal(*p, true))).map(|p| p.0).take(3).collect()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{Meta, ThumbState};

    fn sets_in(t: &Ends, names: &[&str]) -> Vec<String> {
        let all: Vec<Entry> = names.iter().map(|n| Entry { rel: n.to_string(), kind: Kind::Image, size: 1, mtime: 0, key: 0, thumb: ThumbState::None, meta: Meta::default(), added: 0, online: false }).collect();
        let all: Vec<&Entry> = all.iter().collect();
        t.sets(&all).into_iter().map(|v| format!("{}: {}", &all[v[0].at].rel[..v[0].common], v.iter().map(|p| t.role(p.row)).collect::<Vec<_>>().join(", "))).collect()
    }

    fn sets(names: &[&str]) -> Vec<String> {
        sets_in(&Ends::default(), names)
    }

    #[test]
    fn names_of_one_texture() {
        assert_eq!(sets(&["T/A_ORM.tga", "T/a_normal.PNG", "T/A_BaseColor.png", "T/B_BaseColor.png", "U/B_Normal.png", "T/x.png"]), ["T/A: BaseColor, Normal DX, ORM"]);
        // The resolution can be anywhere near the end.
        assert_eq!(sets(&["r_4K-PNG_Color.png", "r_4K-PNG_NormalDX.png", "r.tga"]), ["r: BaseColor, Normal DX"]);
        let bark = ["b_03_ambientOcclusion_1k.png", "b_03_baseColor_1k.png", "b_03_height_1k.png", "b_03_normal_gl_1k.png", "b_03_normal_dx_1k.png", "b_03_ORM.tga", "b_03_ORH_1.tga"];
        assert_eq!(sets(&bark), ["b_03: BaseColor, Normal DX, Normal GL, ORM, AO, Height"]);
        assert_eq!(sets(&["w_ambient_occlusion_2k.png", "w_ORH.tga"]), ["w: ORH, AO"]);
        assert_eq!(sets(&["石_Normal.png", "石_ORM.png", "_Normal.png", "_ORM.png", "_1k_Normal.png"]), ["石: Normal DX, ORM"]);
    }

    #[test]
    fn what_cuts_holes() {
        let cuts = |e: &Ends, names: &[&str]| {
            let all: Vec<Entry> = names.iter().map(|n| Entry { rel: n.to_string(), kind: Kind::Image, size: 1, mtime: 0, key: 0, thumb: ThumbState::None, meta: Meta::default(), added: 0, online: n.ends_with("tga") }).collect();
            let mut v: Vec<_> = e.cuts(&all.iter().collect::<Vec<_>>()).into_iter().map(|(a, b, i)| (names[a].to_string(), names[b.at].to_string(), b.channel, i)).collect();
            v.sort();
            v
        };
        let is = |a: &str, b: &str, c, i| (a.to_string(), b.to_string(), c, i);
        let e = Ends::default();
        assert_eq!(cuts(&e, &["F_1.png", "F_1_Opacity.png", "F_2.png", "G_BaseColor.png", "G_Normal.png", "H_Opacity.png"]), [is("F_1.png", "F_1_Opacity.png", 0, false)]);
        assert_eq!(cuts(&e, &["F_1.png", "F_1_Opacity.tga"]), []);
        let mut rows = first_table();
        let mut own = EndRow { ends: vec!["_BCO".into()], channels: [Holds::BaseColor, Holds::Nothing, Holds::Nothing, Holds::Opacity], ..Default::default() };
        own.inverted[3] = true;
        rows.push(own);
        let e = Ends::new(rows);
        assert_eq!(cuts(&e, &["A_BCO.png", "B_BCO.png", "B_Normal.png"]), [is("A_BCO.png", "A_BCO.png", 3, true), is("B_BCO.png", "B_BCO.png", 3, true)]);
        assert_eq!(["A_BCO.png", "A_BaseColor.png", "x.png", "A_ORM.png", "A_Normal.png", "A_Opacity.png"].map(|n| e.see_through(n)), [true, true, true, false, false, false]);
    }

    #[test]
    fn a_name_without_an_end() {
        assert_eq!(sets(&["F_1.png", "F_1_Opacity.png", "F_Opacity.png"]), ["F_1: BaseColor, Opacity"]);
        assert_eq!(sets(&["F.png", "F.tga", "F_Opacity.png"]), Vec::<String>::new());
        assert_eq!(sets(&["F.png", "F.tga", "F_Opacity.png", "F_Normal.png"]), ["F: Normal DX, Opacity"]);
        assert_eq!(sets(&["F.png", "F_2.png"]), Vec::<String>::new());
    }

    #[test]
    fn ends_of_one_letter() {
        assert_eq!(sets(&["Door_R.png", "Door_L.png", "Door.png", "Door_R.tga"]), Vec::<String>::new());
        assert_eq!(sets(&["Door_R.png", "Door_D.png"]), ["Door: BaseColor, Roughness"]);
        assert_eq!(sets(&["Door_R.png", "Door_Normal.png"]), ["Door: Normal DX, Roughness"]);
    }

    #[test]
    fn a_table_of_ones_own() {
        assert_eq!(read_ends(" _MRA, ORM、-n,,_ , _mra,a/b"), ["_MRA", "_ORM", "-n", "_ab"]);
        let mra = EndRow { ends: read_ends("mra"), channels: [Holds::Metallic, Holds::Roughness, Holds::Ao, Holds::Nothing], inverted: [false, true, false, false], opengl: false };
        assert_eq!((mra.role(), mra.contents().len(), mra.contents()[1]), ("mra".into(), 3, ("G", Holds::Roughness, true)));
        let mut rows = vec![mra, EndRow { ends: read_ends("id"), ..Default::default() }];
        assert_eq!(sets_in(&Ends::new(rows.clone()), &["a_id.png", "a_MRA.png", "a_Normal.png"]), ["a: mra, id"]);
        assert!(doubled(&rows).is_empty() && doubled(&first_table()).is_empty());
        rows[1].ends.push("_Mra".into());
        assert_eq!(doubled(&rows), ["_mra"]);
        assert_eq!(serde_json::from_value::<Vec<EndRow>>(serde_json::to_value(&rows).unwrap()).unwrap(), rows);
        assert!(sets_in(&Ends::new(vec![]), &["a_id.png", "a_MRA.png"]).is_empty());
    }

    fn kin(names: &[&str]) -> (Vec<String>, Vec<String>) {
        let all: Vec<Entry> = names.iter().map(|n| Entry { rel: n.to_string(), kind: Kind::Image, size: 1, mtime: 0, key: 0, thumb: ThumbState::None, meta: Meta::default(), added: 0, online: false }).collect();
        let all: Vec<&Entry> = all.iter().collect();
        let k = Ends::default().kin(&all, 0);
        let of = |v: Vec<Part>| v.into_iter().map(|p| all[p.at].rel[p.common..].to_string()).collect();
        (of(k.parts), of(k.strays))
    }

    #[test]
    fn what_seems_to_belong_to_a_texture() {
        let (p, s) = kin(&["T/R_BaseColor.png", "T/R_ORM.png", "T/r_Nrml_2k.png", "T/Rock_Nrml.png", "T/R_02.png", "T/R_02_x.png", "T/R_Moss.png", "T/R_Moss_Normal.png", "T/R_Moss_x.png", "T/R.png"]);
        assert_eq!((p, s), (vec!["_BaseColor.png".to_string(), "_ORM.png".into()], vec!["_Nrml_2k.png".to_string()]));
        // Also with a picture that is no set, and with a name without an end.
        assert_eq!(kin(&["R_D.png", "R_Bump.png"]), (vec!["_D.png".into()], vec!["_Bump.png".into()]));
        assert_eq!(kin(&["R.png", "R_Bump.png", "R_N.png", "Q.png"]).1, ["_Bump.png"]);
        let t = Ends::default();
        assert_eq!([t.end_of("石_1k_Normal_GL_4K-PNG.png"), t.end_of("a_nrm.tga"), t.end_of("a_x.png")], [Some("_Normal_GL"), Some("_nrm"), None]);
    }

    #[test]
    fn where_everything_comes_from() {
        let t = first_table();
        let of = |ends: &[&str]| ends.iter().map(|e| t.iter().find(|r| r.ends.iter().any(|x| x == e)).unwrap().clone()).collect::<Vec<_>>();
        let rows = of(&["_BaseColor", "_Normal_GL", "_Normal", "_ORM", "_AO", "_ORH"]);
        let s = sources(&rows, Some(0), |_, _| false);
        let at = |s: &HashMap<Holds, Source>, h| s.get(&h).map(|x: &Source| (x.at, x.channel));
        assert_eq!([Holds::BaseColor, Holds::Normal, Holds::Ao, Holds::Roughness, Holds::Metallic, Holds::Height, Holds::Opacity].map(|h| at(&s, h)), [Some((0, 0)), Some((2, 0)), Some((4, 0)), Some((3, 1)), Some((3, 2)), Some((5, 2)), None]);
        // Of two that are alike, the one that somebody chose; of two colours that of the material.
        let rows = of(&["_BaseColor", "_AO", "_Diff", "_AO"]);
        assert_eq!(at(&sources(&rows, Some(2), |n, _| n == 3), Holds::Ao), Some((3, 0)));
        assert_eq!([at(&sources(&rows, Some(2), |_, _| false), Holds::BaseColor), at(&sources(&rows, Some(2), |n, _| n == 0), Holds::BaseColor)], [Some((2, 0)), Some((0, 0))]);
    }

    #[test]
    fn a_rule_for_one_end() {
        let t = first_table();
        let mut dx = t[2].clone();
        dx.opengl = false;
        let v = with_end(&t, "_normal_gl", &dx);
        assert_eq!((v.len(), v[1].ends.last().unwrap().as_str(), v[2].ends.join(" ")), (t.len(), "_normal_gl", "_NormalGL".into()));
        // A line that has nothing left goes, and something new comes in its place.
        let mut what = EndRow::plain();
        what.hold(0, Holds::Roughness);
        what.hold(1, Holds::Ao);
        let v = with_end(&t, "_ORM", &what);
        assert_eq!((v[3].ends.join(" "), v[4].ends.join(" ")), ("_OcclusionRoughnessMetallic".into(), "_ORM".into()));
        assert_eq!((v.len(), with_end(&v, "_ORM", &t[3]).len(), doubled(&v).len()), (t.len() + 1, t.len(), 0));
        assert_eq!(with_end(&t, "_Nrml", &t[1])[1].ends.last().unwrap(), "_Nrml");
        what.hold(0, Holds::Normal);
        assert_eq!(what.channels, [Holds::Normal, Holds::Nothing, Holds::Nothing, Holds::Nothing]);
    }

    #[test]
    fn names_without_their_ends() {
        let t = Ends::default();
        let all = ["T_Rock_Roughness.png", "T_Rock_ORM.PNG", "RockMask.png", "T_岩_AO.v2.tga", "T_Rock_AO_2k.png", "a_2k_Roughness.png", "_AO.png", "plain", "x.y_R.png"];
        assert_eq!(all.map(|n| t.stem(n)), ["T_Rock", "T_Rock", "RockMask", "T_岩_AO.v2", "T_Rock", "a", "_AO", "plain", "x.y"]);
    }

    #[test]
    fn what_lies_on_the_pile() {
        let t = Ends::default();
        let pile = |v: &[u16]| t.pile(v.iter().map(|r| Some(*r)));
        assert_eq!(pile(&[0, 1, 2, 3, 4]), [0, 1, 3]);
        assert_eq!(pile(&[2, 3]), [0, 1]);
    }
}
