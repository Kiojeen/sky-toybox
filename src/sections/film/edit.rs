//! Changing the film: adding, cutting, copying and pasting shots, acts and titles.

use super::*;

impl Film {
    /// Adds a shot of `scene` seen from `pose` after the one under the playhead, and goes there.
    pub(super) fn add_shot(&mut self, cx: &mut Cx, scene: u64, pose: Pose, at_end: bool) {
        let after = if at_end { None } else { self.now(&cx.session.project.film).map(|n| n.0) };
        let film = &mut cx.session.project.film;
        let shot = Shot {
            id: film.new_id(),
            name: film.free_name(),
            scene,
            secs: SHOT,
            join: Default::default(),
            camera: CameraTrack::still(pose),
            roles: Vec::new(),
            look: ShotLook::default(),
        };
        let i = film.insert_shot(after, shot);
        let at = film.starts()[i];
        self.sel = Sel::Shot;
        self.seek(at, cx);
    }

    /// The camera of the shot under the playhead as it stands, with its scene.
    pub(super) fn pose_now(&self, cx: &Cx) -> Option<(u64, Pose)> {
        let project = &cx.session.project;
        let (i, t) = self.now(&project.film)?;
        let shot = &project.film.shots[i];
        let scene = project.scene_by_id(shot.scene).unwrap_or(project.scene());
        let pose = match self.loose {
            Some((id, p)) if id == shot.id => p,
            _ => staged::aim(shot, scene, t),
        };
        Some((scene.id, pose))
    }

    /// Keeps `pose` as a key at the playhead.
    pub(super) fn key(&mut self, cx: &mut Cx) {
        let Some((scene, mut pose)) = self.pose_now(cx) else { return };
        let Some((i, t)) = self.now(&cx.session.project.film) else { return };
        let project = &mut cx.session.project;
        if let Some(c) = project.scenes.iter().find(|s| s.id == scene).and_then(|s| staged::carry(&project.film.shots[i], s, t)) {
            pose = c.undo(pose);
        }
        let shot = &mut project.film.shots[i];
        let k = shot.camera.set_key(t, pose);
        self.sel = Sel::Key(shot.id, k);
        self.loose = None;
        cx.ctx.request_repaint();
    }

    /// Puts the camera at `pose` for the shot: the whole of it when it stands still.
    pub(super) fn aim_shot(&mut self, cx: &mut Cx, pose: Pose) {
        let Some((i, t)) = self.now(&cx.session.project.film) else { return };
        let fps = cx.session.project.film.fps.max(1) as f32;
        let shot = &mut cx.session.project.film.shots[i];
        self.loose = Some((shot.id, pose));
        let on_key = shot.camera.keys.iter().any(|k| (k.t - t).abs() < 0.6 / fps);
        if on_key || shot.camera.keys.is_empty() {
            self.key(cx);
        }
    }

    pub(super) fn cut(&mut self, cx: &mut Cx) {
        let at = self.at;
        let film = &mut cx.session.project.film;
        let done = match self.sel {
            Sel::Sound(id) => film.cut_sound(id, at).map(Sel::Sound),
            _ => film.cut_at(at).map(|_| Sel::Shot),
        };
        match done {
            Some(s) => {
                self.sel = s;
                self.seek(at, cx);
            }
            None => cx.notes.info("Put the playhead inside a shot or sound, away from its edges and from a dissolve, to cut it"),
        }
    }

    pub(super) fn delete(&mut self, cx: &mut Cx) {
        let now = self.now(&cx.session.project.film);
        let film = &mut cx.session.project.film;
        match self.sel {
            Sel::Shot => {
                if let Some((i, _)) = now {
                    film.remove_shot(i);
                }
            }
            Sel::Key(shot, i) => {
                if let Some(s) = film.shot_mut(shot)
                    && s.camera.keys.len() > 1
                    && i < s.camera.keys.len()
                {
                    s.camera.keys.remove(i);
                } else {
                    cx.notes.info("A shot keeps at least one camera key");
                    return;
                }
            }
            Sel::Act { shot, kid, id } => {
                if let Some(s) = film.shot_mut(shot) {
                    s.role_mut(kid).acts.retain(|a| a.id != id);
                }
            }
            Sel::Mark { shot, kid, i } => {
                if let Some(s) = film.shot_mut(shot) {
                    let path = &mut s.role_mut(kid).path;
                    if i < path.len() {
                        path.remove(i);
                    }
                }
            }
            Sel::Sound(id) => film.sounds.iter_mut().for_each(|t| t.clips.retain(|c| c.id != id)),
            Sel::Title(id) => film.titles.retain(|t| t.id != id),
            Sel::Kid(_) => return,
        }
        self.sel = Sel::Shot;
        self.loose = None;
    }

    pub(super) fn duplicate(&mut self, cx: &mut Cx) {
        let now = self.now(&cx.session.project.film);
        let film = &mut cx.session.project.film;
        match self.sel {
            Sel::Sound(id) => {
                if let Some(c) = film.sound(id).cloned() {
                    let new = film.new_id();
                    film.place_sound(film::SoundClip { id: new, start: c.start + c.secs, ..c });
                    self.sel = Sel::Sound(new);
                }
            }
            Sel::Title(id) => {
                if let Some(t) = film.title(id).cloned() {
                    let new = film.new_id();
                    film.titles.push(Title { id: new, start: t.start + t.secs, ..t });
                    self.sel = Sel::Title(new);
                }
            }
            Sel::Act { shot, kid, id } => {
                let new = film.new_id();
                if let Some(s) = film.shot_mut(shot)
                    && let Some(a) = s.role(kid).and_then(|r| r.acts.iter().find(|a| a.id == id)).cloned()
                {
                    s.role_mut(kid).acts.push(Act { id: new, start: a.start + a.secs, ..a });
                    self.sel = Sel::Act { shot, kid, id: new };
                }
            }
            _ => {
                if let Some(i) = now.and_then(|(i, _)| film.duplicate_shot(i)) {
                    let at = film.starts()[i];
                    self.sel = Sel::Shot;
                    self.seek(at, cx);
                }
            }
        }
    }

    /// What the selection would copy.
    pub(super) fn copyable(&self, cx: &Cx) -> Option<Copied> {
        let film = &cx.session.project.film;
        let (i, _) = self.now(film)?;
        match self.sel {
            Sel::Shot => film.shots.get(i).cloned().map(Copied::Shot),
            Sel::Key(shot, _) => film.shot(shot).map(|s| Copied::Camera(s.camera.clone())),
            Sel::Kid(kid) | Sel::Mark { kid, .. } => {
                let shot = match self.sel {
                    Sel::Mark { shot, .. } => film.shot(shot)?,
                    _ => film.shots.get(i)?,
                };
                shot.role(kid).filter(|r| !r.acts.is_empty() || !r.path.is_empty()).cloned().map(Copied::Role)
            }
            Sel::Act { shot, kid, id } => film.shot(shot)?.role(kid)?.acts.iter().find(|a| a.id == id).cloned().map(Copied::Act),
            Sel::Sound(id) => film.sound(id).cloned().map(Copied::Sound),
            Sel::Title(id) => film.title(id).cloned().map(Copied::Title),
        }
    }

    /// Keeps a copy of the selection; with `cut`, takes it out of the film as well.
    pub(super) fn copy(&mut self, cx: &mut Cx, cut: bool) {
        let Some(c) = self.copyable(cx) else {
            cx.notes.info("Select a shot, camera key, emote, kid, sound or title to copy it");
            return;
        };
        let what = c.name();
        self.copied = Some(c);
        if cut {
            self.delete(cx);
            cx.notes.info(format!("Cut the {what}. Paste puts it back at the playhead"));
        } else {
            cx.notes.info(format!("Copied the {what}. Paste puts it at the playhead"));
        }
    }

    /// Puts what was copied at the playhead: shots go after the one under it, sounds and titles
    /// start there, and a kid's emotes, path or camera go into the shot under it.
    pub(super) fn paste(&mut self, cx: &mut Cx) {
        let Some(c) = self.copied.clone() else {
            cx.notes.info("Nothing is copied yet");
            return;
        };
        let at = self.at;
        let project = &mut cx.session.project;
        let now = self.now(&project.film);
        // The kid it goes to: the one selected, else the one it came from, else the active one.
        let kid = match self.sel {
            Sel::Kid(k) | Sel::Act { kid: k, .. } | Sel::Mark { kid: k, .. } => Some(k),
            _ => None,
        };
        let kid = kid.or(match &c {
            Copied::Role(r) => Some(r.kid).filter(|k| project.find_kid(*k).is_some()),
            _ => None,
        });
        let kid = kid.or_else(|| project.kid().map(|k| k.id));
        let film = &mut project.film;
        match c {
            Copied::Shot(shot) => {
                let i = film.paste_shot(&shot, now.map(|n| n.0));
                let start = film.starts()[i];
                self.sel = Sel::Shot;
                self.seek(start, cx);
                return;
            }
            Copied::Sound(clip) => self.sel = Sel::Sound(film.paste_sound(&clip, at)),
            Copied::Title(title) => {
                self.sel = Sel::Title(film.paste_title(&title, at));
                self.reveal = true;
            }
            Copied::Act(act) => {
                let (Some((i, t)), Some(kid)) = (now, kid) else { return cx.notes.info("Put the playhead in a shot, with a kid to give the emote to") };
                if let Some(id) = film.paste_act(i, kid, &act, t) {
                    self.sel = Sel::Act { shot: film.shots[i].id, kid, id };
                }
            }
            Copied::Role(role) => {
                let (Some((i, _)), Some(kid)) = (now, kid) else { return cx.notes.info("Put the playhead in a shot, with a kid to give it to") };
                film.paste_role(i, kid, &role);
                self.sel = Sel::Kid(kid);
            }
            Copied::Camera(camera) => {
                let Some((i, _)) = now else { return cx.notes.info("Put the playhead in a shot to give it the camera") };
                film.shots[i].paste_camera(&camera);
                self.sel = Sel::Shot;
            }
        }
        self.loose = None;
        cx.ctx.request_repaint();
    }

    /// Gives `kid` an emote `t` seconds into shot `i`, as long as it naturally takes.
    pub(super) fn add_act(&mut self, cx: &mut Cx, i: usize, kid: u64, t: f32, label: &str, clip: Vec<ClipRef>, effects: bool) {
        let round = clips::emote_secs(&clip, true, 1.0, cx.lib);
        let film = &mut cx.session.project.film;
        let id = film.new_id();
        let shot = &mut film.shots[i];
        let start = t.clamp(0.0, (shot.secs - 0.5).max(0.0));
        // A held pose has no length of its own.
        let secs = if round > 0.2 { round.max(0.8) } else { 2.0 };
        let acts = &mut shot.role_mut(kid).acts;
        // One thing at a time: what was there ends where this begins.
        for a in acts.iter_mut().filter(|a| a.start < start && a.start + a.secs > start) {
            a.secs = (start - a.start).max(film::edit::MIN_CLIP);
        }
        acts.push(Act { id, start, secs, label: label.into(), clips: clip, speed: 1.0, looping: true, trim: 0.0, effects });
        acts.sort_by(|a, b| a.start.total_cmp(&b.start));
        self.sel = Sel::Act { shot: shot.id, kid, id };
    }

    pub(super) fn add_title(&mut self, cx: &mut Cx) {
        let film = &mut cx.session.project.film;
        let mut t = Title::new(film.new_id(), self.at);
        t.secs = t.secs.min((film.secs() - self.at).max(1.0));
        self.sel = Sel::Title(t.id);
        film.titles.push(t);
        self.reveal = true;
    }
}

/// The pace a kid walks its path at in a shot, or will once it has one.
pub(super) fn pace_of(role: Option<&film::Role>, usual: f32) -> f32 {
    role.and_then(|r| if r.path.len() > 1 { r.pace_now() } else { r.pace }).unwrap_or(usual)
}

/// Has a kid walk its path at `pace`, so the walk takes as long as that needs; a path still to
/// be laid is laid at it. The shot waits for the kid to arrive.
pub(super) fn walk_at(shot: &mut Shot, kid: u64, pace: f32) {
    let role = shot.role_mut(kid);
    if role.path.len() > 1 {
        let end = role.set_pace(pace);
        shot.secs = shot.secs.max(end + 0.5);
    } else {
        role.pace = Some(pace.clamp(*film::edit::PACES.start(), *film::edit::PACES.end()));
    }
}
