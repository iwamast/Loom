//! Protocol and client for the `loom-viewer` process (JSON lines over stdin/stdout).
//! It draws into a child window of the main window. Being a separate process, it can take
//! gigabytes for an 8K texture, or crash on a damaged file, without affecting the main window,
//! and all of its memory is returned when it exits.
use anyhow::{Context, Result};
pub use loom_media::tones::{Space, Tones};
use serde::{Deserialize, Serialize};
use std::io::{BufRead, BufReader, Write};
use std::path::{Path, PathBuf};
use std::process::{Child, ChildStdin, Command, Stdio};

/// How a mesh is shown.
#[derive(Clone, Copy, Debug, Default, PartialEq, Serialize, Deserialize)]
pub enum Look {
    #[default]
    Lit,
    /// Lit, with the edges of the polygons on top.
    Wire,
    /// Laid out flat by its first UV set.
    Uv,
}

#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
pub struct Opts {
    /// 0: colour, 1-4: a single channel (R, G, B, A) as grey.
    pub channel: u8,
    /// Brightness in stops.
    pub ev: f32,
    /// Repetitions per axis.
    pub tiles: u8,
    pub look: Look,
}

impl Default for Opts {
    fn default() -> Self {
        Self { channel: 0, ev: 0.0, tiles: 1, look: Look::Lit }
    }
}

/// From where a model is seen in a window of its own.
#[derive(Clone, Copy, Debug, Default, PartialEq, Serialize, Deserialize)]
pub enum View {
    #[default]
    Persp,
    Top,
    Front,
    Side,
}

/// What the surface of a model looks like.
#[derive(Clone, Copy, Debug, Default, PartialEq, Serialize, Deserialize)]
pub enum Paint {
    /// The same grey everywhere.
    #[default]
    Clay,
    /// Colours and pictures of its materials.
    Materials,
    /// A colour for each material, to tell them apart.
    Slots,
    /// The colours of its vertices, or `Clay` if it has none.
    Colors,
}

/// Where the light comes from.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct Light {
    /// A panorama. Without one there is a plain light.
    pub image: Option<PathBuf>,
    /// Degrees to the right, seen from the front.
    pub turn: f32,
    /// Brightness in stops.
    pub ev: f32,
    /// The panorama is seen behind the model.
    pub back: bool,
}

/// What the window of a model shows besides the model.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Stage {
    /// `Lit` or `Uv`.
    pub look: Look,
    /// The edges of the polygons on top.
    pub wire: bool,
    pub paint: Paint,
    /// Of the vertex colours. 0: all, 1-4: a single one (R, G, B, A) as grey.
    pub channel: u8,
    /// Which level of detail is seen, if there are any.
    pub lod: u32,
    pub normals: bool,
    /// Faces that are seen from behind stand out.
    pub backs: bool,
    pub pivots: bool,
    pub solids: bool,
    pub light: Light,
    pub view: View,
    pub grid: bool,
    pub numbers: bool,
    pub person: bool,
    pub bones: bool,
    /// This is a quick look: the right button does nothing, as the keys for flying belong to something else.
    pub quick: bool,
    /// The animation begins again after its end.
    pub loops: bool,
    /// 1 is as fast as it is meant.
    pub speed: f32,
    /// 0xRRGGBB: behind everything, and of the lines.
    pub ground: u32,
    pub ink: u32,
    /// Of the numbers.
    pub font: String,
}

impl Default for Stage {
    fn default() -> Self {
        Self { look: Look::Lit, wire: false, paint: Paint::Clay, channel: 0, lod: 0, normals: false, backs: false, pivots: false, solids: false, light: Light::default(), view: View::Persp, grid: true, numbers: true, person: true, bones: false, quick: false, loops: true, speed: 1.0, ground: 0x131313, ink: 0x6c6e74, font: "Segoe UI".into() }
    }
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub enum Cmd {
    /// Sent first when this is the window of a model and not a quick look.
    Stage(Stage),
    /// `keep` leaves the camera alone (the same file was saved again).
    /// `page`: from 0, of a file that has several.
    Open { seq: u64, path: PathBuf, keep: bool, page: u32 },
    Opts(Opts),
    /// Pictures for `Info::textures`, those that were found, and after them more for `covers`. The model must have been
    /// shown already. What is not named any more is thrown away.
    /// `fabrics`: for each material, what it has besides its colour, taken from the same pictures.
    Textures { seq: u64, files: Vec<Option<PathBuf>>, covers: Vec<Option<Cover>>, #[serde(default)] fabrics: Vec<Fabric> },
    /// Asks what is in a picture.
    Tones { path: PathBuf },
    /// Fits the content into the window. The window of a model keeps the side it is seen from.
    Fit,
    /// One image pixel per screen pixel.
    ActualSize,
    /// Forgets the content and frees its memory.
    Close,
    /// The animation of a model: whether it runs, which one, and from which frame on (else from where it is).
    /// `turn` counts these up.
    Play { turn: u64, on: bool, take: usize, from: Option<i32> },
}

/// An animation, in frames with the numbers of the file.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct Take {
    pub name: String,
    pub start: i32,
    pub end: i32,
    /// The first and the last frame between which anything changes.
    pub moves: (i32, i32),
}

/// How much there is to see of a model at one level of detail.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Count {
    pub level: u32,
    pub triangles: u64,
    pub vertices: u64,
    pub parts: u32,
    pub materials: u32,
    pub uv_sets: u32,
    pub size: [f32; 3],
    /// Vertices with a normal that has no length.
    pub blunt: u64,
}

/// What only stops things.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct Solid {
    pub name: String,
    /// There is no mesh that it is for.
    pub lonely: bool,
}

#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Info {
    pub width: u32,
    pub height: u32,
    pub channels: u8,
    pub bits: u8,
    pub float: bool,
    pub triangles: u64,
    pub curves: u32,
    /// Those that belong to nothing.
    pub points: u64,
    pub vertices: u64,
    pub parts: u32,
    pub materials: u32,
    pub uv_sets: u32,
    pub size: Option<[f32; 3]>,
    pub meters: bool,
    /// Pictures that the materials name.
    pub textures: Vec<Texture>,
    /// If the model has none, a single one without a name stands for all of it.
    pub slots: Vec<Slot>,
    pub bones: u32,
    /// Those in which anything moves.
    pub takes: Vec<Take>,
    /// Frames in a second.
    pub fps: f64,
    /// One for each level of detail, if there are any; what is said above is about the first.
    pub lods: Vec<Count>,
    pub solids: Vec<Solid>,
    /// It has vertex colours.
    pub colors: bool,
    pub blunt: u64,
    /// Of a picture.
    pub tones: Option<Tones>,
    /// Drawn from lines, and how large this page of it is in points. They are counted from 0.
    pub page: Option<[f32; 2]>,
    pub at: u32,
    pub pages: u32,
    /// Only the small picture that another program put into its file.
    pub small: bool,
    /// Why there is no more than that.
    pub why: Option<String>,
}

/// A picture as a model names it: from the folder of the model, and on the computer where it was made.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct Texture {
    pub rel: String,
    pub abs: String,
}

/// A material of a model.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct Slot {
    pub name: String,
    /// Which of the pictures it has, for its colour and for its holes.
    pub base: Option<u32>,
    pub cut: Option<u32>,
    /// As on the screen.
    pub color: Option<[u8; 3]>,
}

/// What is seen of a material instead of what the file says: one of the pictures, or a colour as on the screen. A
/// picture that is not there, or not yet, changes nothing.
#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
pub enum Cover {
    Picture(usize),
    Color([u8; 3]),
}

/// One channel (0-3) of one of the pictures.
#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
pub struct Channel {
    pub file: usize,
    pub channel: u8,
    pub inverted: bool,
}

/// What a surface has besides its colour. What is not there is as it is without any of this.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct Fabric {
    /// A picture, and whether green points up in it, as in OpenGL.
    pub normal: Option<(usize, bool)>,
    pub rough: Option<Channel>,
    pub metal: Option<Channel>,
    pub ao: Option<Channel>,
    pub opacity: Option<Channel>,
    pub glow: Option<usize>,
}

impl Fabric {
    pub fn channels(&self) -> [Option<Channel>; 4] {
        [self.rough, self.metal, self.ao, self.opacity]
    }
}

/// Size of the small picture of a panorama.
pub const STRIP: (u32, u32) = (512, 256);

#[derive(Clone, Debug, Serialize, Deserialize)]
pub enum Event {
    /// The (hidden) child window exists.
    Ready { hwnd: isize },
    /// Drawn and ready to be shown.
    Loaded { seq: u64, info: Info },
    /// `info`: what is known about it anyway.
    Failed { seq: u64, error: String, busy: bool, info: Option<Info> },
    /// Screen pixels per image pixel.
    Zoom(f32),
    /// The wheel changed how fast one flies, in metres per second.
    Speed(f32),
    /// One of the pictures of the model with this number is there, or cannot be read.
    Texture { seq: u64, n: usize, error: Option<String> },
    /// What was asked with `Cmd::Tones`.
    Tones { path: PathBuf, tones: std::result::Result<Tones, String> },
    /// Which frame is seen, and whether it goes on from there. `turn`: of the last `Cmd::Play`.
    Frame { seq: u64, turn: u64, take: usize, frame: i32, on: bool },
    /// For each of `Info::solids`: whether it has a hole, and whether it is dented. Comes later, if at all.
    Flaws { seq: u64, flaws: Vec<(bool, bool)> },
    /// The light was turned with the mouse, and stands at so many degrees.
    Turned(f32),
    /// The panorama is in use. `strip` has `STRIP` pixels of three bytes each, written with two digits for each byte.
    Panorama { image: PathBuf, strip: String },
    NoPanorama { image: PathBuf, error: String },
    #[serde(skip)]
    Exited,
}

pub struct Client {
    child: Child,
    stdin: Option<ChildStdin>,
}

impl Client {
    pub fn spawn(exe: &Path, parent: isize, on_event: impl Fn(Event) + Send + 'static) -> Result<Self> {
        let mut cmd = Command::new(exe);
        cmd.arg(parent.to_string()).stdin(Stdio::piped()).stdout(Stdio::piped()).stderr(Stdio::null());
        let mut child = cmd.spawn().with_context(|| exe.display().to_string())?;
        let stdin = child.stdin.take();
        let out = BufReader::new(child.stdout.take().context("no stdout")?);
        std::thread::spawn(move || {
            for line in out.lines() {
                let Ok(line) = line else { break };
                if let Ok(e) = serde_json::from_str(&line) {
                    on_event(e);
                }
            }
            on_event(Event::Exited);
        });
        Ok(Self { child, stdin })
    }

    pub fn id(&self) -> u32 {
        self.child.id()
    }

    pub fn send(&mut self, c: &Cmd) -> Result<()> {
        let s = self.stdin.as_mut().context("closed")?;
        let mut line = serde_json::to_vec(c)?;
        line.push(b'\n');
        s.write_all(&line)?;
        Ok(())
    }
}

impl Drop for Client {
    fn drop(&mut self) {
        self.stdin.take();
        let _ = self.child.kill();
        let _ = self.child.wait();
    }
}
