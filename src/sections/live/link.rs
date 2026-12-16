//! What is known of the running game: from its log, and from the add-on once the user put it in.

use super::prefs::Pace;
use crate::core::Cx;
use live::follow::{Seen, Watch};
use live::pictures::Pictures;
use live::session::{Connected, Level, Session, Status};
use live::setup::{self, Obstacle, Places, State};
use live::shaders::Library;
use live::world::Moment;
use std::path::PathBuf;
use std::sync::Arc;

/// After so many seconds of a running game without the add-on, something is missing.
const PATIENCE: f64 = 12.0;

/// How it stands between the game and the app, for everything that shows it.
#[derive(Clone, Debug, PartialEq)]
pub enum Tie {
    /// The game does not run.
    Off,
    /// It runs, and its log says where it is.
    Log,
    /// The add-on shows everything.
    Live(Connected),
}

/// The add-on on this computer.
pub struct AddOn {
    pub places: Places,
    pub state: State,
}

#[derive(Default)]
pub struct Link {
    root: Option<PathBuf>,
    watch: Option<Watch>,
    session: Option<Session>,
    /// `None` where the add-on cannot work at all.
    pub add_on: Option<AddOn>,
    pub obstacle: Option<Obstacle>,
    looked: bool,
    riding: bool,
    number: u64,
    pub moment: Option<Arc<Moment>>,
    /// The level the app shows, for a reader that starts later.
    level: Level,
    /// When the game was first seen running without the add-on in it.
    alone: Option<f64>,
    /// What a test says about the game, instead of the game itself.
    #[cfg(test)]
    pub told: Option<Told>,
}

#[cfg(test)]
#[derive(Clone, Default)]
pub struct Told {
    pub seen: Seen,
    pub status: Option<Status>,
}

impl Link {
    /// Starts what is needed and takes what is new. Called while the section is open. Returns
    /// true when another copy of the game is used from now on.
    /// `riding`: the game's camera is followed, which needs to see it often.
    pub fn follow(&mut self, cx: &mut Cx, riding: bool) -> bool {
        self.riding = riding;
        let other = self.root != cx.lib.root;
        if other {
            *self = Self {
                root: cx.lib.root.clone(),
                #[cfg(test)]
                told: self.told.take(),
                ..Self::default()
            };
        }
        if let Some(root) = self.root.clone() {
            self.look_around(cx, root);
        }
        other
    }

    fn look_around(&mut self, cx: &mut Cx, root: PathBuf) {
        if !std::mem::replace(&mut self.looked, true) {
            self.obstacle = setup::obstacle(&root);
            self.add_on = self.places().filter(|_| self.obstacle.is_none()).map(|places| AddOn { state: setup::state(&places), places });
        }
        // Tests never look at the user's own game.
        #[cfg(test)]
        {
            self.told.get_or_insert_with(Told::default);
        }
        #[cfg(not(test))]
        self.hear(cx, &root);
        match self.tie() {
            Tie::Log => _ = self.alone.get_or_insert(cx.now),
            _ => self.alone = None,
        }
    }

    #[cfg_attr(test, allow(dead_code))]
    fn hear(&mut self, cx: &mut Cx, root: &std::path::Path) {
        if self.watch.is_none() {
            let ctx = cx.ctx.clone();
            self.watch = Some(Watch::start(root, move || ctx.request_repaint()));
        }
        if let Some(w) = &self.watch {
            w.rest(false);
        }
        self.listen(cx);
        if let Some(s) = &self.session {
            let pace = cx.prefs.live.pace.every();
            s.pace(if self.riding { pace.and(Pace::Smooth.every()) } else { pace });
            if let Some((n, m)) = s.moment(self.number) {
                (self.number, self.moment) = (n, Some(m));
            }
        }
    }

    /// Listens for the add-on as long as it is in place.
    fn listen(&mut self, cx: &Cx) {
        if !self.is_installed() {
            self.session = None;
            return;
        }
        let Some(install) = cx.lib.install.clone().filter(|_| self.session.is_none()) else { return };
        let ctx = cx.ctx.clone();
        let read = move || Ok((Arc::new(Library::read(&install.assets)?), Arc::new(Pictures::read(&install))));
        let session = Session::start(read, move || ctx.request_repaint());
        session.set_level(self.level.clone());
        self.session = Some(session);
        self.number = 0;
    }

    #[cfg(not(test))]
    fn places(&self) -> Option<Places> {
        Places::here().ok()
    }

    /// Nor do they look into, or write to, the user's own folders.
    #[cfg(test)]
    fn places(&self) -> Option<Places> {
        let home = std::env::temp_dir().join(format!("toybox-live-{}", std::process::id()));
        Some(Places::within(&home.join("data"), home.join("channel")))
    }

    /// Nobody looks: the log is left alone and nothing is asked of the game.
    pub fn rest(&self) {
        if let Some(w) = &self.watch {
            w.rest(true);
        }
        if let Some(s) = &self.session {
            s.pace(None);
        }
    }

    pub fn seen(&self) -> Option<Seen> {
        #[cfg(test)]
        if let Some(t) = &self.told {
            return Some(t.seen.clone());
        }
        self.watch.as_ref()?.seen()
    }

    /// How it stands with the add-on; `None` while nobody listens for it.
    pub fn status(&self) -> Option<Status> {
        #[cfg(test)]
        if let Some(t) = &self.told {
            return t.status.clone();
        }
        Some(self.session.as_ref()?.status())
    }

    pub fn tie(&self) -> Tie {
        match (self.status(), self.seen()) {
            (Some(Status::Connected(c)), _) => Tie::Live(c),
            (_, Some(s)) if s.runs => Tie::Log,
            _ => Tie::Off,
        }
    }

    pub fn is_live(&self) -> bool {
        matches!(self.tie(), Tie::Live(_))
    }

    /// Folder name of the level the game has open, or had when it ran last.
    pub fn level(&self) -> Option<String> {
        self.seen()?.level
    }

    pub fn is_installed(&self) -> bool {
        self.add_on.as_ref().is_some_and(|a| a.state == State::Ready)
    }

    /// The game runs, the add-on is in place, and still it has not been heard of.
    pub fn is_missing(&self, now: f64) -> bool {
        self.is_installed() && self.alone.is_some_and(|since| now - since > PATIENCE)
    }

    pub fn install(&mut self) -> anyhow::Result<()> {
        let Some(a) = &mut self.add_on else { return Ok(()) };
        let done = setup::install(&a.places);
        a.state = setup::state(&a.places);
        self.alone = None;
        done
    }

    pub fn remove(&mut self) -> anyhow::Result<()> {
        let Some(a) = &mut self.add_on else { return Ok(()) };
        // The door has to close first: it lies in the folder that goes.
        self.session = None;
        let done = setup::remove(&a.places);
        a.state = setup::state(&a.places);
        done
    }

    /// Tells the add-on's reader which level the app has, so it leaves that out.
    pub fn set_level(&mut self, level: Level) {
        self.level = level.clone();
        self.moment = None;
        if let Some(s) = &self.session {
            s.set_level(level);
        }
    }

    /// Looks once, while the pace is paused.
    pub fn look(&self) {
        if let Some(s) = &self.session {
            s.look();
        }
    }
}
