//! Pictures that belong to one texture, told by the ends of their names. A table says what each end means.
use crate::{Entry, Kind};
use serde::{Deserialize, Serialize};
use std::collections::HashMap;
use std::collections::hash_map::Entry as Slot;
use std::hash::{Hash, Hasher};

/// What one channel holds.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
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

    #[test]
    fn what_lies_on_the_pile() {
        let t = Ends::default();
        let pile = |v: &[u16]| t.pile(v.iter().map(|r| Some(*r)));
        assert_eq!(pile(&[0, 1, 2, 3, 4]), [0, 1, 3]);
        assert_eq!(pile(&[2, 3]), [0, 1]);
    }
}
