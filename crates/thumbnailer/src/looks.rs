//! What Unreal Engine shows on the materials of a model, by their names.
use serde::{Deserialize, Serialize};
use std::collections::HashMap;
use std::path::PathBuf;

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub enum Coat {
    /// A picture, and when it was changed.
    Picture(PathBuf, u64),
    /// As on the screen.
    Color([u8; 3]),
}

/// One slot of a mesh in Unreal: its name, the one it had in the file, and what is on it.
pub type Slot<T = Coat> = (String, String, Option<T>);

/// Several things of one name that do not look the same tell nothing: these have `None`. With something else than a
/// `Coat`, that is what is found by the same names.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Looks<T = Coat> {
    materials: HashMap<String, Option<T>>,
    meshes: HashMap<String, Option<Vec<Slot<T>>>>,
}

impl<T> Default for Looks<T> {
    fn default() -> Self {
        Self { materials: HashMap::new(), meshes: HashMap::new() }
    }
}

/// As Unreal names it when it takes in a file. Upper and lower case are the same to it.
fn plain(name: &str) -> String {
    // Maya puts the name of the file that something came from before it.
    let name = name.rsplit(':').next().unwrap_or(name);
    name.trim().chars().map(|c| if c.is_whitespace() || "\"',/.|&!~@#(){}[]=;^%$`\\".contains(c) { '_' } else { c }).flat_map(char::to_lowercase).collect()
}

fn put<T: PartialEq>(all: &mut HashMap<String, Option<T>>, name: &str, v: T) {
    all.entry(plain(name)).and_modify(|o| if o.as_ref() != Some(&v) { *o = None }).or_insert(Some(v));
}

impl<T: PartialEq> Looks<T> {
    pub fn material(&mut self, name: &str, coat: T) {
        put(&mut self.materials, name, coat);
    }

    pub fn mesh(&mut self, name: &str, slots: Vec<Slot<T>>) {
        put(&mut self.meshes, name, slots.into_iter().map(|(a, b, c)| (plain(&a), plain(&b), c)).collect());
    }

    pub fn is_empty(&self) -> bool {
        self.materials.is_empty() && self.meshes.is_empty()
    }

    /// The material of that name; if there is none, what the mesh with the name of the file has in that slot.
    /// `only`: the model has no other, so that it goes with the only slot of the mesh whatever their names are.
    pub fn of(&self, model: &str, material: &str, only: bool) -> Option<&T> {
        let name = plain(material);
        if let Some(Some(c)) = self.materials.get(&name) {
            return Some(c);
        }
        let slots = self.meshes.get(&plain(model))?.as_ref()?;
        slots.iter().find(|s| s.1 == name).or_else(|| slots.iter().find(|s| s.0 == name)).or_else(|| slots.first().filter(|_| only && slots.len() == 1))?.2.as_ref()
    }

}

/// The same in every version of the program.
fn fnv1a(text: &[u8]) -> u64 {
    text.iter().fold(0xcbf2_9ce4_8422_2325, |h, b| (h ^ *b as u64).wrapping_mul(0x100_0000_01b3))
}

/// What cuts holes into a picture: a channel of a picture in the project.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Cut {
    pub rel: String,
    pub channel: u8,
    pub inverted: bool,
}

/// By the path of the picture below the root.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct Cuts(HashMap<String, Cut>);

impl Cuts {
    pub fn new(all: impl Iterator<Item = (String, Cut)>) -> Self {
        Self(all.map(|(rel, c)| (rel.to_lowercase(), c)).collect())
    }

    pub fn of(&self, rel: &str) -> Option<&Cut> {
        self.0.get(&rel.to_lowercase())
    }

    /// Another number means that a model with these pictures looks different.
    pub fn sign(&self, rels: &[String]) -> u64 {
        fnv1a(&serde_json::to_vec(&rels.iter().map(|r| self.of(r)).collect::<Vec<_>>()).unwrap_or_default())
    }
}

impl Looks {
    /// Tells whether a model would look different from when it was last drawn.
    pub fn sign(&self, model: &str, materials: &[String]) -> u64 {
        let all: Vec<_> = materials.iter().map(|m| self.of(model, m, materials.len() == 1)).collect();
        let text = serde_json::to_vec(&all).unwrap_or_default();
        fnv1a(&text)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn found_by_name() {
        let (red, blue, green) = (Coat::Color([255, 0, 0]), Coat::Color([0, 0, 255]), Coat::Picture("D:/g.png".into(), 7));
        let mut l = Looks::<Coat>::default();
        l.material("MI_Roof", red.clone());
        l.material("MI_Twice", red.clone());
        l.material("MI_Twice", blue.clone());
        l.material("MI_Same", blue.clone());
        l.material("mi_same", blue.clone());
        l.mesh("SM_House", vec![("Wall".into(), "aiStandardSurface6".into(), Some(green.clone())), ("MI_Twice".into(), "MI_Twice".into(), Some(blue.clone())), ("Bare".into(), "Bare".into(), None)]);
        assert_eq!(l.of("x", "SM_Bld:mi_roof", false), Some(&red));
        assert_eq!((l.of("x", "MI_Twice", false), l.of("SM_House", "MI_Twice", false), l.of("x", "MI_Same", false)), (None, Some(&blue), Some(&blue)));
        assert_eq!((l.of("sm_house", "aiStandardSurface6", false), l.of("SM_House", "wall", false), l.of("SM_House", "Bare", false), l.of("SM_Hut", "Wall", false)), (Some(&green), Some(&green), None, None));

        l.mesh("SM_Pot", vec![("Clay".into(), "initialShadingGroup".into(), Some(green.clone()))]);
        assert_eq!((l.of("SM_Pot", "", true), l.of("SM_Pot", "", false), l.of("SM_House", "", true)), (Some(&green), None, None));

        let names = ["MI_Roof".to_string(), "other".into()];
        let before = l.sign("x", &names);
        l.material("MI_New", red);
        assert_eq!(l.sign("x", &names), before);
        l.material("other", blue);
        assert_ne!(l.sign("x", &names), before);
        assert_eq!(serde_json::from_slice::<Looks>(&serde_json::to_vec(&l).unwrap()).unwrap(), l);
    }
}
