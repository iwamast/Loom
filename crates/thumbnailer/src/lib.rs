//! Protocol and client for the `loom-thumbnailer` worker process (JSON lines over stdin/stdout).
//! Decoding happens in a separate process so that huge images and damaged files cannot
//! take memory from, or crash, the main window.
pub mod looks;
use anyhow::{Context, Result};
use serde::{Deserialize, Serialize};
use std::io::{BufRead, BufReader, Write};
use std::path::{Path, PathBuf};
use std::process::{Child, ChildStdin, Command, Stdio};

/// Longest side of a cached thumbnail.
pub const THUMB_SIZE: u32 = 256;

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct Request {
    pub id: u64,
    pub path: PathBuf,
    pub out: PathBuf,
    /// Models have their materials on.
    #[serde(default)]
    pub dress: bool,
    /// An alpha channel says what can be seen.
    #[serde(default)]
    pub cut: bool,
}

/// What the worker is told. All of it holds for the requests that come after it.
#[derive(Clone, Debug, Serialize, Deserialize)]
pub enum Tell {
    Make(Request),
    /// The project, and all pictures in it: models often name them by paths of other computers.
    Images(PathBuf, Vec<String>),
    Looks(looks::Looks),
    Cuts(looks::Cuts),
}

#[derive(Clone, Debug, Default, Serialize, Deserialize)]
#[serde(default)]
pub struct Reply {
    pub id: u64,
    pub error: Option<String>,
    /// The file could not be opened right now (still being written); worth another try.
    pub busy: bool,
    pub width: Option<u32>,
    pub height: Option<u32>,
    pub channels: Option<u8>,
    pub bits: Option<u8>,
    pub float: bool,
    pub triangles: Option<u64>,
    pub vertices: Option<u64>,
    pub parts: Option<u32>,
    pub dress: Option<Dress>,
}

/// What a model has on.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Dress {
    pub materials: Vec<String>,
    /// From `Looks::sign`.
    pub sign: u64,
    /// Names of the pictures that the file itself asks for, and of those that cut holes, in small letters.
    pub pictures: Vec<String>,
    /// The pictures on it that are in the project.
    pub bases: Vec<String>,
    /// From `Cuts::sign`.
    pub cuts: u64,
}

pub enum Event {
    Reply(Reply),
    /// The worker is gone; unanswered requests are lost.
    Exited,
}

pub struct Client {
    child: Child,
    stdin: Option<ChildStdin>,
}

impl Client {
    pub fn spawn(exe: &Path, mut on_event: impl FnMut(Event) + Send + 'static) -> Result<Self> {
        let mut cmd = Command::new(exe);
        cmd.stdin(Stdio::piped()).stdout(Stdio::piped()).stderr(Stdio::null());
        #[cfg(windows)]
        {
            use std::os::windows::process::CommandExt;
            const CREATE_NO_WINDOW: u32 = 0x0800_0000;
            const BELOW_NORMAL_PRIORITY_CLASS: u32 = 0x0000_4000;
            cmd.creation_flags(CREATE_NO_WINDOW | BELOW_NORMAL_PRIORITY_CLASS);
        }
        let mut child = cmd.spawn().with_context(|| exe.display().to_string())?;
        let stdin = child.stdin.take();
        let out = BufReader::new(child.stdout.take().context("no stdout")?);
        std::thread::spawn(move || {
            for line in out.lines() {
                let Ok(line) = line else { break };
                if let Ok(r) = serde_json::from_str(&line) {
                    on_event(Event::Reply(r));
                }
            }
            on_event(Event::Exited);
        });
        Ok(Self { child, stdin })
    }

    pub fn id(&self) -> u32 {
        self.child.id()
    }

    pub fn send(&mut self, r: &Tell) -> Result<()> {
        let s = self.stdin.as_mut().context("closed")?;
        let mut line = serde_json::to_vec(r)?;
        line.push(b'\n');
        s.write_all(&line)?;
        Ok(())
    }
}

impl Drop for Client {
    fn drop(&mut self) {
        // Output files are renamed into place, so stopping mid-job leaves nothing broken.
        self.stdin.take();
        let _ = self.child.kill();
        let _ = self.child.wait();
    }
}
