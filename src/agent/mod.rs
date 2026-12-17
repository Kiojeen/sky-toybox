//! Films made by other programs: a server for the Model Context Protocol, started with
//! `sky-toybox mcp`, that gives an AI agent the app's scenes, kids, cameras, sounds and encoder
//! without its window. See `docs/agents.md`.
//!
//! * [`rpc`]: the protocol. [`tools`]: what is offered, and the shape of each request.
//! * [`guide`]: what an agent has to know of units, directions and filming.
//! * [`find`]: what the game has. [`cast`]: scenes, kids, props, titles and sounds. [`shot`]:
//!   cameras and what happens before them. [`see`]: pictures back to the agent. [`write`]: files.
//! * Music: [`sheet`] (the sheet at hand), [`sheet_edit`] (its notes), [`sheet_text`] (notes as
//!   text) and [`sheet_files`] (open, save, export, sound). Kids: [`outfit`] (suggestions) and
//!   [`portrait`] (pictures). [`printing`] checks a kid for a printer, [`textures`] saves one.

mod cast;
mod find;
mod guide;
mod outfit;
mod portrait;
mod printing;
mod rpc;
mod see;
mod sheet;
mod sheet_edit;
mod sheet_files;
mod sheet_text;
mod shot;
#[cfg(test)]
mod tests;
mod textures;
mod tools;
mod write;

use crate::core::{Jobs, Library, Prefs, Project, Scene};
use crate::stage::Stage;
use anyhow::{Context as _, Result, bail, ensure};
use rpc::Reply;
use serde::Deserialize;
use serde::de::DeserializeOwned;
use serde_json::Value;
use std::collections::HashMap;
use std::path::PathBuf;
use std::sync::Arc;
use std::time::{Duration, Instant};

/// Steps that can be taken back.
const PAST: usize = 100;
/// Longest wait for a level to load.
const PATIENCE: Duration = Duration::from_secs(300);

/// Runs the server until its client leaves. Returns the program's exit code.
pub fn serve() -> i32 {
    let prefs = Prefs::load();
    let root = data::game::install::find_install(prefs.game_path.as_deref());
    let made = root.context("Sky was not found. Choose its folder in the app's preferences, or set SKY_PATH.").and_then(|root| {
        let gpu = render::headless::gpu().context("there is no graphics card the app can use")?;
        Ok(Director::new(&root, gpu, prefs))
    });
    match made {
        Ok(mut d) => {
            rpc::run(&mut d);
            0
        }
        Err(e) => {
            // Standard output belongs to the protocol.
            eprintln!("{e:#}");
            1
        }
    }
}

pub struct Director {
    ctx: egui::Context,
    gpu: egui_wgpu::RenderState,
    lib: Library,
    stage: Stage,
    jobs: Jobs,
    pool: Arc<audio::Pool>,
    prefs: Prefs,
    project: Project,
    path: Option<PathBuf>,
    /// Earlier states, oldest first.
    past: Vec<Project>,
    writing: Option<write::Writing>,
    /// How the last export ended.
    written: Option<Result<String, String>>,
    /// The sheet of music at hand, with its own way back.
    draft: music::sheet::Draft,
    /// The file it is kept in, once it was saved.
    sheet_path: Option<PathBuf>,
    /// The game's instruments and the recordings of those that were played, read when first needed.
    instruments: Option<Arc<::music::Instruments>>,
    kits: HashMap<String, Arc<::music::Loaded>>,
    textures: Option<Arc<data::game::texture::items::Items>>,
}

/// What `undo` takes back.
#[derive(Default, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Undo {
    /// `film` (the default: scenes, kids, props, shots, titles and sounds) or `sheet`.
    what: Option<String>,
}

/// A thing by its name or its number.
#[derive(Clone, Debug, Deserialize)]
#[serde(untagged)]
pub enum Ref {
    Id(u64),
    Name(String),
}

impl std::fmt::Display for Ref {
    fn fmt(&self, f: &mut std::fmt::Formatter) -> std::fmt::Result {
        match self {
            Self::Id(i) => write!(f, "{i}"),
            Self::Name(n) => write!(f, "{n}"),
        }
    }
}

impl Ref {
    fn is(&self, id: u64, name: &str) -> bool {
        match self {
            Self::Id(i) => *i == id,
            Self::Name(n) => n.trim().eq_ignore_ascii_case(name.trim()) || n.parse() == Ok(id),
        }
    }

    /// The one thing that is meant, out of `all` by id and name.
    fn pick<'a>(&self, what: &str, all: impl Iterator<Item = (u64, &'a str)> + Clone) -> Result<u64> {
        let found: Vec<u64> = all.clone().filter(|(i, n)| self.is(*i, n)).map(|(i, _)| i).collect();
        match found[..] {
            [one] => Ok(one),
            [] => {
                let have: Vec<String> = all.map(|(i, n)| format!("{n} ({i})")).collect();
                bail!("there is no {what} {self}; there {}", if have.is_empty() { "are none yet".into() } else { format!("are: {}", have.join(", ")) })
            }
            _ => bail!("more than one {what} is called {self}; use the number: {}", found.iter().map(u64::to_string).collect::<Vec<_>>().join(", ")),
        }
    }
}

/// Reads a tool's arguments. What is wrong with them is told in words a model can act on.
fn read<T: DeserializeOwned>(v: Value) -> Result<T> {
    serde_json::from_value(v).map_err(|e| anyhow::anyhow!("the request does not fit: {e}"))
}

impl Director {
    pub fn new(root: &std::path::Path, gpu: egui_wgpu::RenderState, prefs: Prefs) -> Self {
        let ctx = egui::Context::default();
        ui::theme::install_fonts(&ctx);
        Self {
            lib: Library::open(root, &ctx),
            stage: Stage::new(&ctx, &gpu),
            ctx,
            gpu,
            jobs: Jobs::default(),
            pool: Arc::default(),
            prefs,
            project: Project { scenes: Vec::new(), ..Project::default() },
            path: None,
            past: Vec::new(),
            writing: None,
            written: None,
            draft: music::sheet::Draft::new(music::Sheet::default()),
            sheet_path: None,
            instruments: None,
            kits: HashMap::new(),
            textures: None,
        }
    }

    pub fn call(&mut self, tool: &str, args: Value) -> Result<Reply> {
        // Answers to `guide` and `export_status` need nothing of the game.
        if tool == "guide" {
            return Ok(guide::full().into());
        }
        self.lib.wait();
        if let Some(e) = &self.lib.error {
            bail!("Sky could not be read: {e}");
        }
        self.lib.follow_animations(&self.project.animations);
        self.fresh_text();
        let busy = matches!(tool, "look" | "preview" | "portrait" | "suggest" | "print_check" | "set_scene" | "set_kid" | "set_prop" | "set_shot" | "open_film" | "set_film" | "undo" | "find" | "film" | "export");
        ensure!(!(busy && self.is_writing()), "the film is being written ({}); wait with export_status, or stop it with export_stop", self.progress());
        let before = self.project.clone();
        let reply = match tool {
            "find" => self.find(read(args)?),
            "set_film" => self.set_film(read(args)?),
            "film" => self.outline(),
            "set_scene" => self.set_scene(read(args)?),
            "set_kid" => self.set_kid(read(args)?),
            "set_prop" => self.set_prop(read(args)?),
            "set_shot" => self.set_shot(read(args)?),
            "set_title" => self.set_title(read(args)?),
            "set_sound" => self.set_sound(read(args)?),
            "remove" => self.remove(read(args)?),
            "undo" => self.undo(read(args)?),
            "set_sheet" => self.set_sheet(read(args)?),
            "set_notes" => self.set_notes(read(args)?),
            "sheet" => self.read_sheet(read(args)?),
            "open_sheet" => self.open_sheet(read(args)?),
            "save_sheet" => self.save_sheet(read(args)?),
            "export_sheet" => self.export_sheet(read(args)?),
            "suggest" => self.suggest(read(args)?),
            "portrait" => self.portrait(read(args)?),
            "print_check" => self.print_check(read(args)?),
            "export_texture" => self.export_texture(read(args)?),
            "look" => self.look(read(args)?),
            "preview" => self.preview(read(args)?),
            "listen" => self.listen(read(args)?),
            "save_film" => self.save(read(args)?),
            "open_film" => self.open(read(args)?),
            "export" => self.export(read(args)?),
            "export_status" => self.export_status(read(args)?),
            "export_stop" => self.export_stop(),
            _ => bail!("there is no tool called {tool}"),
        };
        match reply {
            Ok(mut r) => {
                for note in std::mem::take(&mut self.stage.notes) {
                    r.text.push_str(&format!("\nNote: {}", note.unwrap_or_else(|e| e)));
                }
                if tool != "undo" && self.project != before {
                    self.past.push(before);
                    if self.past.len() > PAST {
                        self.past.remove(0);
                    }
                }
                Ok(r)
            }
            Err(e) => {
                // Half a change is worse than none.
                self.project = before;
                self.stage.notes.clear();
                Err(e)
            }
        }
    }

    fn undo(&mut self, u: Undo) -> Result<Reply> {
        if u.what.as_deref() == Some("sheet") {
            let was = self.draft.step(false).context("there is nothing to take back in the sheet")?;
            let s = (**self.draft.sheet()).clone();
            return Ok(format!("Took back \u{201c}{was}\u{201d}.\n{}", self.sheet_head(&s)?).into());
        }
        ensure!(matches!(u.what.as_deref(), None | Some("film")), "`what` is film or sheet");
        self.project = self.past.pop().context("there is nothing to take back")?;
        Ok(format!("Took back the last change.\n{}", self.outline()?.text).into())
    }

    /// Lets go of letters drawn for earlier pictures. Text needs a frame to have begun.
    fn fresh_text(&self) {
        self.ctx.run_ui(Default::default(), |_| {}).textures_delta.clear();
    }

    // ---- scenes ----

    fn scene_id(&self, r: &Ref) -> Result<u64> {
        r.pick("scene", self.project.scenes.iter().map(|s| (s.id, s.name.as_str())))
    }

    fn scene(&self, id: u64) -> Result<&Scene> {
        self.project.scene_by_id(id).context("the scene is gone")
    }

    fn scene_mut(&mut self, id: u64) -> Result<&mut Scene> {
        self.project.scenes.iter_mut().find(|s| s.id == id).context("the scene is gone")
    }

    fn kid_id(&self, scene: u64, r: &Ref) -> Result<u64> {
        let s = self.scene(scene)?;
        r.pick("kid", s.kids.iter().map(|k| (k.id, k.name.as_str()))).with_context(|| format!("in the scene {}", s.name))
    }

    /// Puts a scene on the stage and waits until its level can be stood on.
    fn ready(&mut self, scene: u64) -> Result<()> {
        let start = Instant::now();
        loop {
            let done = self.stage.scene_ready(&self.gpu, &mut self.lib, &mut self.project, scene, &self.ctx, &mut self.jobs);
            if done {
                break;
            }
            if start.elapsed() > PATIENCE {
                self.stage.set().cancel_loading();
                bail!("the level took too long to load");
            }
            std::thread::sleep(Duration::from_millis(5));
        }
        if self.scene(scene)?.level.is_some()
            && let Some(e) = self.stage.set().failed()
        {
            bail!("the level could not be loaded: {e}");
        }
        // The stage tells this once; a change that was taken back would lose it.
        if let Some(o) = self.stage.level_origin()
            && let Some(l) = &mut self.scene_mut(scene)?.level
        {
            l.origin.get_or_insert(o);
        }
        Ok(())
    }

    /// The ground at `(x, z)` that lies nearest to the height `near`, of the scene on the stage.
    fn ground(&self, x: f32, z: f32, near: f32) -> Option<f32> {
        let mut best: Option<f32> = None;
        let mut top = near + 600.0;
        for _ in 0..24 {
            let Some(y) = self.stage.floor(x, z, top) else { break };
            if best.is_none_or(|b| (y - near).abs() < (b - near).abs()) {
                best = Some(y);
            }
            if y <= near {
                break;
            }
            top = y - 0.5;
        }
        best
    }

    /// A place given as `[x, y, z]`, or `[x, z]` for the ground there.
    fn place(&self, scene: u64, p: &[f32], near: f32) -> Result<[f32; 3]> {
        ensure!(p.iter().all(|v| v.is_finite() && v.abs() < 1e5), "places have to be ordinary numbers");
        match *p {
            [x, y, z] => Ok([x, y, z]),
            [x, z] if self.scene(scene)?.level.is_none() => Ok([x, self.ground(x, z, near).unwrap_or(0.0), z]),
            [x, z] => {
                let y = self.ground(x, z, near).with_context(|| format!("there is no ground at x {x}, z {z}; give [x, y, z] for a place in the air"))?;
                Ok([x, y, z])
            }
            _ => bail!("a place is [x, z] on the ground, or [x, y, z]"),
        }
    }
}
