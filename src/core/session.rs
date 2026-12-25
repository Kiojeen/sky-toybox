//! The open project: where it is saved, its undo history, autosave and recovery.

use super::project::{Project, import_old_scene};
use super::{DIRS, Prefs};
use anyhow::{Context, Result};
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::time::{Duration, Instant};

pub const EXTENSION: &str = "skytoy";
const UNDO_STEPS: usize = 200;
const AUTOSAVE_EVERY: Duration = Duration::from_secs(20);

struct Step {
    before: Arc<Project>,
    label: &'static str,
}

pub struct Session {
    pub project: Project,
    pub path: Option<PathBuf>,
    /// The project as of the last recorded step.
    seen: Arc<Project>,
    saved: Arc<Project>,
    undo: Vec<Step>,
    redo: Vec<Step>,
    /// Counts every change to `project` that came from undo, redo or opening a file, so the
    /// stage knows to rebuild what it derived.
    pub generation: u64,
    autosaved: Option<Arc<Project>>,
    last_autosave: Instant,
    recovery_file: PathBuf,
}

impl Session {
    pub fn new(project: Project) -> Self {
        let p = Arc::new(project.clone());
        Self {
            project,
            path: None,
            seen: p.clone(),
            saved: p,
            undo: Vec::new(),
            redo: Vec::new(),
            generation: 0,
            autosaved: None,
            last_autosave: Instant::now(),
            recovery_file: super::recovery::own().to_path_buf(),
        }
    }

    /// Records a step if the project changed since the last one. Call when the pointer is up,
    /// so a drag is one step.
    pub fn record(&mut self) -> bool {
        self.look_where_the_user_looks();
        if *self.seen == self.project {
            return false;
        }
        let now = Arc::new(self.project.clone());
        let before = std::mem::replace(&mut self.seen, now);
        let label = describe(&before, &self.seen);
        self.redo.clear();
        self.undo.push(Step { before, label });
        if self.undo.len() > UNDO_STEPS {
            self.undo.remove(0);
        }
        true
    }

    /// Which scene is open is kept in the file, but opening another one is not a change to undo
    /// or to save.
    fn look_where_the_user_looks(&mut self) {
        let open = self.project.open;
        for p in [&mut self.seen, &mut self.saved] {
            if p.open != open && p.scene_by_id(open).is_some() {
                Arc::make_mut(p).open = open;
            }
        }
    }

    /// Takes the project's present state as the starting point of the next step, without
    /// recording one: for values the app fills in itself.
    pub fn absorb(&mut self) {
        if *self.seen != self.project {
            let clean = !self.is_dirty();
            self.seen = Arc::new(self.project.clone());
            if clean {
                self.saved = self.seen.clone();
            }
        }
    }

    pub fn can_undo(&self) -> Option<&'static str> {
        self.undo.last().map(|s| s.label)
    }

    pub fn can_redo(&self) -> Option<&'static str> {
        self.redo.last().map(|s| s.label)
    }

    /// Returns the undone step's name.
    pub fn undo(&mut self) -> Option<&'static str> {
        self.record();
        let step = self.undo.pop()?;
        self.redo.push(Step { before: self.seen.clone(), label: step.label });
        self.restore(step.before);
        Some(step.label)
    }

    pub fn redo(&mut self) -> Option<&'static str> {
        let step = self.redo.pop()?;
        self.undo.push(Step { before: self.seen.clone(), label: step.label });
        self.restore(step.before);
        Some(step.label)
    }

    fn restore(&mut self, to: Arc<Project>) {
        // Undo changes the work, not where the user is looking.
        let open = self.project.open;
        self.project = (*to).clone();
        if self.project.scene_by_id(open).is_some() {
            self.project.open = open;
        }
        self.seen = Arc::new(self.project.clone());
        self.generation += 1;
    }

    pub fn is_dirty(&self) -> bool {
        self.project != *self.saved
    }

    /// Replaces everything, as after opening a file.
    pub fn replace(&mut self, project: Project, path: Option<PathBuf>) {
        let recovery_file = self.recovery_file.clone();
        let generation = self.generation + 1;
        *self = Self::new(project);
        self.path = path;
        self.recovery_file = recovery_file;
        self.generation = generation;
        let _ = std::fs::remove_file(&self.recovery_file);
    }

    /// Takes over work a broken run left behind, and its file: it counts as unsaved.
    pub fn restore_lost(&mut self, copy: &Path) -> Result<()> {
        let mut project: Project = serde_json::from_str(&std::fs::read_to_string(copy)?)?;
        project.repair();
        self.replace(project, None);
        self.saved = Arc::new(Project::default());
        let _ = std::fs::remove_file(copy);
        Ok(())
    }

    /// Goes on where a phone ended the app: with the work that was not saved, or else with the
    /// project that was open.
    pub fn come_back(&mut self, open: Option<&Path>) -> Result<()> {
        let open = open.filter(|p| p.is_file());
        match (super::recovery::lost_work().first(), open) {
            (Some((copy, _)), _) => {
                self.restore_lost(copy)?;
                self.path = open.map(Path::to_path_buf);
                Ok(())
            }
            (None, Some(p)) => self.open(p),
            (None, None) => Ok(()),
        }
    }

    /// Opens a project, or a scene from Sky Kid Studio as a new project.
    pub fn open(&mut self, path: &Path) -> Result<()> {
        let text = std::fs::read_to_string(path).with_context(|| format!("could not open {}", path.display()))?;
        let stem = path.file_stem().map(|s| s.to_string_lossy().into_owned()).unwrap_or_default();
        if path.extension().is_some_and(|e| e == EXTENSION) {
            let mut p: Project = serde_json::from_str(&text).with_context(|| format!("{} is damaged", path.display()))?;
            p.repair();
            p.name = stem;
            self.replace(p, Some(path.to_path_buf()));
            return Ok(());
        }
        let mut p = Project { scenes: Vec::new(), name: stem, ..Project::default() };
        let scene = import_old_scene(&text, &mut p).with_context(|| format!("{} is not a project or scene", path.display()))?;
        p.open = scene.id;
        p.scenes.push(scene);
        p.repair();
        // Saved as a project next time; the old scene file stays as it is.
        self.replace(p, None);
        Ok(())
    }

    pub fn save(&mut self, path: &Path) -> Result<()> {
        let path = if path.extension().is_some_and(|e| e == EXTENSION) { path.to_path_buf() } else { path.with_extension(EXTENSION) };
        self.project.name = path.file_stem().map(|s| s.to_string_lossy().into_owned()).unwrap_or_default();
        data::paths::save_json(&path, &self.project)?;
        self.seen = Arc::new(self.project.clone());
        self.saved = self.seen.clone();
        self.path = Some(path);
        let _ = std::fs::remove_file(&self.recovery_file);
        self.autosaved = None;
        Ok(())
    }

    /// Keeps a recovery copy of unsaved work. Cheap to call every frame.
    pub fn autosave(&mut self) {
        if self.last_autosave.elapsed() < AUTOSAVE_EVERY {
            return;
        }
        self.last_autosave = Instant::now();
        if !self.is_dirty() || self.autosaved.as_deref() == Some(&*self.seen) {
            return;
        }
        let (copy, to) = (self.seen.clone(), self.recovery_file.clone());
        self.autosaved = Some(copy.clone());
        std::thread::spawn(move || {
            if let Err(e) = data::paths::save_json(&to, &*copy) {
                eprintln!("could not write the recovery copy: {e:#}");
            }
        });
    }

    /// Writes the recovery copy at once, before the system may end the app.
    pub fn keep_now(&mut self) {
        self.record();
        if self.is_dirty()
            && let Err(e) = data::paths::save_json(&self.recovery_file, &*self.seen)
        {
            eprintln!("could not write the recovery copy: {e:#}");
        }
    }

    /// Call when the app closes normally: the recovery copy is not needed.
    pub fn close(&mut self) {
        super::recovery::finish();
    }

    pub fn title(&self) -> String {
        if self.path.is_none() && self.project.name == "Untitled" { "Untitled".into() } else { self.project.name.clone() }
    }
}

pub fn projects_dir(prefs: &Prefs) -> PathBuf {
    prefs.recent.first().and_then(|p| p.parent()).map(Path::to_path_buf).unwrap_or_else(|| DIRS.data_dir().join("projects"))
}

/// What changed, for the undo menu.
fn describe(a: &Project, b: &Project) -> &'static str {
    if a.film != b.film {
        let (x, y) = (&a.film, &b.film);
        return if x.shots.len() != y.shots.len() {
            if y.shots.len() > x.shots.len() { "add shot" } else { "delete shot" }
        } else if x.shots.iter().zip(&y.shots).any(|(p, q)| p.scene != q.scene) {
            "shot place"
        } else if x.sounds != y.sounds {
            "sound edit"
        } else if x.titles != y.titles {
            "title edit"
        } else if x.shots.iter().zip(&y.shots).any(|(p, q)| p.camera != q.camera) {
            "camera move"
        } else if x.shots.iter().zip(&y.shots).any(|(p, q)| p.roles != q.roles) {
            "acting"
        } else {
            "film edit"
        };
    }
    if a.print != b.print {
        return "print settings";
    }
    if a.repaints != b.repaints {
        return "texture";
    }
    if a.messages != b.messages {
        return match b.messages.len().cmp(&a.messages.len()) {
            std::cmp::Ordering::Greater => "add message",
            std::cmp::Ordering::Less => "delete message",
            std::cmp::Ordering::Equal => "message",
        };
    }
    if a.sheets != b.sheets {
        return match b.sheets.len().cmp(&a.sheets.len()) {
            std::cmp::Ordering::Greater => "add sheet",
            std::cmp::Ordering::Less => "delete sheet",
            std::cmp::Ordering::Equal => "sheet edit",
        };
    }
    if a.animations != b.animations {
        return match b.animations.len().cmp(&a.animations.len()) {
            std::cmp::Ordering::Greater => "add animation",
            std::cmp::Ordering::Less => "delete animation",
            std::cmp::Ordering::Equal => "animation",
        };
    }
    if a.scenes.len() != b.scenes.len() {
        return if b.scenes.len() > a.scenes.len() { "add scene" } else { "delete scene" };
    }
    for (s, t) in a.scenes.iter().zip(&b.scenes) {
        if s == t {
            continue;
        }
        if s.kids.len() != t.kids.len() {
            return if t.kids.len() > s.kids.len() { "add kid" } else { "delete kid" };
        }
        if s.memory != t.memory {
            return "memory";
        }
        for (k, l) in s.kids.iter().zip(&t.kids) {
            if k.outfit.items != l.outfit.items {
                return "outfit";
            }
            if k.outfit != l.outfit {
                return "dye";
            }
            if k.play != l.play {
                return "emote";
            }
            if k.pose != l.pose {
                return "pose";
            }
            if k.at != l.at {
                return "move";
            }
            if (k.height, k.chibi) != (l.height, l.chibi) {
                return "size";
            }
        }
        if s.props.len() != t.props.len() {
            return if t.props.len() > s.props.len() { "add prop" } else { "delete prop" };
        }
        if s.props != t.props {
            return "prop";
        }
        if s.groups != t.groups {
            return "group";
        }
        if s.name != t.name || s.space != t.space {
            return "design";
        }
        if s.level != t.level {
            return "level";
        }
        if s.style != t.style {
            return "style";
        }
        if s.wind != t.wind {
            return "wind";
        }
        if s.lighting != t.lighting || s.rig != t.rig || s.background != t.background || s.level_look != t.level_look {
            return "light";
        }
        if s.bookmarks != t.bookmarks {
            return "camera spot";
        }
    }
    "change"
}

#[cfg(test)]
mod tests {
    use super::*;
    use data::look::RenderStyle;

    #[test]
    fn one_history_covers_every_part() {
        let mut s = Session::new(Project::starter());
        assert!(!s.record() && !s.is_dirty());
        s.project.scene_mut().style = RenderStyle::VanGogh;
        assert!(s.record());
        s.project.film.titles.push(film::Title::new(1, 0.0));
        s.project.film.open = 1.0;
        assert!(s.record());
        assert_eq!(s.can_undo(), Some("title edit"));
        assert_eq!(s.undo(), Some("title edit"));
        assert!(s.project.film.titles.is_empty());
        assert_eq!(s.undo(), Some("style"));
        assert!(!s.is_dirty());
        assert_eq!(s.redo(), Some("style"));
        assert_eq!(s.project.scene().style, RenderStyle::VanGogh);
        // A new edit drops the redo branch.
        s.project.print.settings.height = 80.0;
        s.record();
        assert_eq!(s.can_redo(), None);
        assert_eq!(s.undo(), Some("print settings"));
    }

    #[test]
    fn undo_catches_an_edit_not_yet_recorded() {
        let mut s = Session::new(Project::starter());
        s.project.scene_mut().pedestal = false;
        s.undo();
        assert!(s.project.scene().pedestal);
    }

    #[test]
    fn saves_and_opens() {
        let dir = std::env::temp_dir().join(format!("toybox-session-{}", std::process::id()));
        let mut s = Session::new(Project::starter());
        s.project.scene_mut().pedestal = false;
        s.save(&dir.join("My film")).unwrap();
        assert!(!s.is_dirty());
        let path = s.path.clone().unwrap();
        assert_eq!(path.extension().unwrap(), EXTENSION);
        let mut t = Session::new(Project::starter());
        t.open(&path).unwrap();
        assert_eq!(t.project, s.project);
        assert_eq!(t.project.name, "My film");
        std::fs::write(dir.join("x.json"), "{}").unwrap();
        assert!(t.open(&dir.join("x.json")).is_err());
        assert_eq!(t.project, s.project, "a failed open changes nothing");
        let _ = std::fs::remove_dir_all(&dir);
    }
}
