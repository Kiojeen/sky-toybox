//! Scenes and what is in them, and what lies over the picture: titles and sounds.

use super::find::{at, like};
use super::rpc::Reply;
use super::shot::Light;
use super::{Director, Ref};
use crate::core::project::LevelRef;
use crate::core::{Kid, Scene};
use crate::stage::build::{fresh, hung, set_turn};
use crate::stage::place::{closet_prop, scenery};
use crate::sections::studio::closet;
use crate::sections::studio::tiles::dye_name;
use crate::stage::clips::emote_secs;
use data::kid::catalog::OutfitSlot;
use data::kid::pose::CapeLevel;
use anyhow::{Context as _, Result, bail, ensure};
use data::game::Progress;
use data::kid::wind::{WindPreset, WindSettings};
use data::look::{LightingPreset, RenderStyle};
use film::{SoundClip, SoundSource, Title, TitlePlace};
use glam::{Quat, Vec3};
use serde::Deserialize;
use std::collections::BTreeMap;
use std::fmt::Write;
use std::path::PathBuf;

/// One of `all`, by its label or its name in the code, whatever the case and the marks in it.
pub fn named<T: Copy + std::fmt::Debug>(what: &str, text: &str, all: &[T], label: impl Fn(T) -> &'static str) -> Result<T> {
    let plain = |s: &str| s.chars().filter(|c| c.is_alphanumeric()).collect::<String>().to_lowercase();
    let want = plain(text);
    let found = all.iter().copied().find(|v| plain(label(*v)) == want || plain(&format!("{v:?}")) == want);
    found.with_context(|| format!("there is no {what} called {text}; there are: {}", all.iter().map(|v| label(*v)).collect::<Vec<_>>().join(", ")))
}

pub fn colour(text: &str) -> Result<[f32; 3]> {
    let h = text.trim().trim_start_matches('#');
    let v = u32::from_str_radix(h, 16).ok().filter(|_| h.len() == 6).with_context(|| format!("{text} is not a colour like #ffcc88"))?;
    Ok([16, 8, 0].map(|s| ((v >> s) & 255) as f32 / 255.0))
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Wind {
    pub kind: Option<String>,
    pub strength: Option<f32>,
    /// Degrees; 0 blows towards +Z, 90 towards +X.
    pub towards: Option<f32>,
}

impl Wind {
    pub fn onto(self, mut w: WindSettings) -> Result<WindSettings> {
        if let Some(k) = self.kind {
            w.enabled = !matches!(k.to_lowercase().as_str(), "none" | "off");
            if w.enabled {
                w.set_preset(named("wind", &k, &WindPreset::ALL, WindPreset::label)?);
            }
        }
        if let Some(s) = self.strength {
            w.strength = s.clamp(0.0, 3.0);
        }
        if let Some(d) = self.towards {
            w.direction_deg = d;
        }
        Ok(w)
    }
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
pub struct SetScene {
    scene: Option<Ref>,
    name: Option<String>,
    level: Option<String>,
    backdrop: Option<String>,
    style: Option<String>,
    lighting: Option<String>,
    light: Option<Light>,
    wind: Option<Wind>,
    events: Option<Vec<String>>,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
pub struct SetKid {
    /// Left out when the project has one scene.
    scene: Option<Ref>,
    kid: Option<Ref>,
    name: Option<String>,
    like: Option<Ref>,
    /// Wear what one of Sky's spirits or guides wears (a name from `find spirits`), with its height.
    as_spirit: Option<String>,
    /// Begin with the starter outfit, before anything else is put on.
    #[serde(default)]
    starter: bool,
    #[serde(default)]
    wear: Vec<String>,
    /// Slots to take the piece off, such as Hat or Mask.
    #[serde(default)]
    take_off: Vec<String>,
    #[serde(default)]
    dye: BTreeMap<String, Vec<String>>,
    cape: Option<CapeArg>,
    height: Option<f32>,
    chibi: Option<bool>,
    at: Option<Vec<f32>>,
    facing: Option<f32>,
    emote: Option<String>,
    /// The emote's level, 1 to 4.
    level: Option<u8>,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
pub struct CapeArg {
    /// The cape's level, 0 to 15: one more diamond for each of the first five, then a frame round
    /// each diamond in turn from the top, then a third piece on each.
    level: Option<u8>,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
pub struct SetProp {
    scene: Ref,
    prop: Option<Ref>,
    name: Option<String>,
    mesh: Option<String>,
    at: Option<Vec<f32>>,
    turn: Option<f32>,
    height: Option<f32>,
    tint: Option<String>,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
pub struct SetTitle {
    title: Option<u64>,
    text: Option<String>,
    under: Option<String>,
    start: Option<f32>,
    secs: Option<f32>,
    place: Option<String>,
    size: Option<f32>,
    color: Option<String>,
    fade: Option<f32>,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
pub struct SetSound {
    sound: Option<u64>,
    /// `Bank/name` as `find` lists it.
    game: Option<String>,
    file: Option<PathBuf>,
    /// The sheet of music at hand, played with its instruments and kept as a sound of the app's.
    #[serde(default)]
    sheet: bool,
    start: Option<f32>,
    secs: Option<f32>,
    trim: Option<f32>,
    volume: Option<f32>,
    fade_in: Option<f32>,
    fade_out: Option<f32>,
    #[serde(rename = "loop")]
    looping: Option<bool>,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Listen {
    game: Option<String>,
    file: Option<PathBuf>,
    /// The sheet of music at hand, played with its instruments.
    #[serde(default)]
    sheet: bool,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Remove {
    what: Thing,
    which: Ref,
    scene: Option<Ref>,
}

#[derive(Clone, Copy, Deserialize)]
#[serde(rename_all = "snake_case")]
enum Thing {
    Scene,
    Kid,
    Prop,
    Shot,
    Title,
    Sound,
}

/// A dye as a colour like #c02020, or by the name of the dye bench's colour.
fn dye_colour(c: &data::kid::catalog::AssetCatalog, text: &str) -> Result<[f32; 3]> {
    if let Ok(v) = colour(text) {
        return Ok(v);
    }
    let want = text.trim();
    let all = || c.dye_colors.iter().map(|d| (dye_name(d), d.rgb()));
    all().find(|(n, _)| n.eq_ignore_ascii_case(want)).map(|(_, v)| v).with_context(|| format!("{text} is neither a colour like #ffcc88 nor a dye of the bench; find dyes lists them"))
}

fn finite(what: &str, v: f32, lo: f32, hi: f32) -> Result<f32> {
    ensure!(v.is_finite() && v >= lo && v <= hi, "{what} has to be between {lo} and {hi}");
    Ok(v)
}

/// A sound's loudness as figures from 0 to 9, and where it swells.
pub fn loudness(label: &str, secs: f32, peaks: &audio::dsp::analysis::Peaks) -> String {
    // Half a second hears a bar's shape; a long piece is told more coarsely.
    let step = if secs > 120.0 { 1.0 } else { 0.5f32 };
    let rate = peaks.sample_rate as f32;
    let n = (secs / step).ceil().min(1200.0) as usize;
    let level = |a: f32, b: f32| (0..peaks.channels).map(|c| peaks.summary(c, (a * rate) as usize, (b * rate) as usize).rms).fold(0.0f32, f32::max);
    let loud: Vec<f32> = (0..n).map(|i| level(i as f32 * step, (i + 1) as f32 * step)).collect();
    let top = loud.iter().copied().fold(1e-6, f32::max);
    let digits: Vec<String> = loud.iter().map(|v| format!("{}", ((v / top).sqrt() * 9.0).round() as u32)).collect();
    let mut out = format!("{label}: {secs:.1} s. Loudness from 0 to 9, one figure each {step} s, ten seconds a line:\n");
    for (i, line) in digits.chunks((10.0 / step) as usize).enumerate() {
        let _ = writeln!(out, "{:>4} s  {}", i * 10, line.concat());
    }
    // Where it suddenly gets louder: good moments for a cut.
    let fine = 0.1f32;
    let m = ((secs / fine) as usize).min(12_000);
    let f: Vec<f32> = (0..m).map(|i| level(i as f32 * fine, (i + 1) as f32 * fine)).collect();
    let mut hits: Vec<(f32, f32)> = (5..m).map(|i| (f[i] - f[i - 5..i].iter().sum::<f32>() / 5.0, i as f32 * fine)).filter(|h| h.0 > top * 0.15).collect();
    hits.sort_by(|a, b| b.0.total_cmp(&a.0));
    let mut kept: Vec<f32> = Vec::new();
    for (_, t) in hits {
        if kept.len() < 24 && kept.iter().all(|k| (k - t).abs() > 0.8) {
            kept.push(t);
        }
    }
    kept.sort_by(f32::total_cmp);
    if !kept.is_empty() {
        let _ = write!(out, "Strongest onsets, good for cuts: {} s", kept.iter().map(|t| format!("{t:.1}")).collect::<Vec<_>>().join(", "));
    }
    out
}

/// The turn at which the front of an item looks towards -Z at 0 degrees and -X at 90, as kids do.
fn towards(item: &items::Item, degrees: f32) -> Quat {
    if item.wall {
        return hung(degrees + 180.0, 0.0);
    }
    Quat::from_rotation_y((degrees + if item.away { 180.0 } else { 0.0 }).to_radians())
}

impl Director {
    pub fn set_scene(&mut self, s: SetScene) -> Result<Reply> {
        let new = s.scene.is_none();
        let id = match &s.scene {
            Some(r) => self.scene_id(r)?,
            None => {
                let name = s.name.clone().context("a new scene needs a name")?;
                ensure!(!self.project.scenes.iter().any(|x| x.name.eq_ignore_ascii_case(&name)), "there is a scene called {name} already; to change it, give `scene`");
                let id = self.project.new_id();
                self.project.scenes.push(Scene { id, name, pedestal: false, ..Scene::default() });
                if self.project.scenes.len() == 1 {
                    self.project.open = id;
                }
                id
            }
        };
        if let Some(l) = &s.level {
            let found = self.lib.levels.iter().find(|i| i.id.eq_ignore_ascii_case(l)).or_else(|| self.lib.levels.iter().find(|i| i.title.eq_ignore_ascii_case(l)));
            let level = found.with_context(|| format!("there is no level called {l}; search with find"))?.id.clone();
            let scene = self.scene_mut(id)?;
            if scene.level.as_ref().is_none_or(|x| x.id != level) {
                ensure!(new || (scene.kids.is_empty() && scene.props.is_empty()), "places differ from level to level: make a new scene for {level}");
                scene.level = Some(LevelRef::new(level));
            }
        }
        if let Some(b) = &s.backdrop {
            let all = &self.stage.presets;
            let found = all.iter().find(|p| p.id.eq_ignore_ascii_case(b) || p.name.eq_ignore_ascii_case(b));
            let stage = found.with_context(|| format!("there is no backdrop called {b}; there are: {}", all.iter().map(|p| p.id.as_str()).collect::<Vec<_>>().join(", ")))?.id.clone();
            self.scene_mut(id)?.stage = stage;
        }
        self.ready(id)?;
        if let Some(e) = &s.events {
            let known: Vec<String> = self.stage.render.level.choices().map(|c| c.events.iter().map(|e| e.name.clone()).collect()).unwrap_or_default();
            for e in e {
                ensure!(known.contains(e), "the level has no event {e}; it has: {}", known.join(", "));
            }
        }
        let light = s.light.map(|l| self.light(l, &self.scene(id)?.level_look)).transpose()?;
        let scene = self.scene_mut(id)?;
        if let (Some(_), Some(n)) = (&s.scene, s.name) {
            scene.name = n;
        }
        if let Some(t) = s.style {
            scene.style = named("style", &t, &RenderStyle::ALL, RenderStyle::label)?;
        }
        if let Some(t) = s.lighting {
            scene.lighting = named("lighting", &t, &LightingPreset::ALL, LightingPreset::label)?;
        }
        if let Some(l) = light {
            scene.level_look = l;
        }
        if let Some(w) = s.wind {
            scene.wind = w.onto(scene.wind)?;
        }
        if let Some(e) = s.events {
            scene.level_look.events = e;
        }
        let scene = self.scene(id)?;
        let mut out = format!("Scene {} ({id})", scene.name);
        if let Some(l) = &scene.level {
            let _ = write!(out, " in {}.", self.lib.level(&l.id).map_or(l.id.clone(), |i| format!("{}, {}", i.title, i.realm)));
            if let Some(p) = self.stage.start_spot() {
                let _ = write!(out, " Players arrive at {}: the ground is good there.", at(p.into()));
            }
            out.push_str(" Look around with `look`, and search it with `find` for spots, things and lights.");
        } else {
            let _ = write!(out, " in the {} backdrop. The floor is at 0.", scene.stage);
        }
        Ok(out.into())
    }

    pub fn set_kid(&mut self, s: SetKid) -> Result<Reply> {
        let scene = self.scene_or_only(s.scene.as_ref())?;
        self.ready(scene)?;
        let (mut kid, new) = match &s.kid {
            Some(r) => {
                let id = self.kid_id(scene, r)?;
                (self.scene(scene)?.kid(id).context("the kid is gone")?.clone(), false)
            }
            None => {
                let name = s.name.clone().context("a new kid needs a name")?;
                ensure!(!self.scene(scene)?.kids.iter().any(|k| k.name.eq_ignore_ascii_case(&name)), "there is a kid called {name} here already; to change it, give `kid`");
                // The same person in another scene looks the same, unless told otherwise.
                let twin = self.project.scenes.iter().flat_map(|s| &s.kids).rev().find(|k| k.name.eq_ignore_ascii_case(&name)).cloned();
                let id = self.project.new_id();
                let mut kid = Kid { id, name, ..twin.unwrap_or_default() };
                kid.at.offset = self.stage.start_spot().unwrap_or_default();
                (kid, true)
            }
        };
        if let Some(r) = &s.like {
            let all: Vec<&Kid> = self.project.scenes.iter().flat_map(|s| &s.kids).filter(|k| r.is(k.id, &k.name) && k.id != kid.id).collect();
            let other = *all.last().with_context(|| format!("there is no kid {r} to look like"))?;
            (kid.outfit, kid.height, kid.chibi) = (other.outfit.clone(), other.height, other.chibi);
        }
        if !new && let Some(n) = s.name {
            kid.name = n;
        }
        let c = self.lib.outfits.clone().context("the closet is not there")?;
        if let Some(name) = &s.as_spirit {
            let world = self.lib.world.clone().context("the game's lists are not there")?;
            let all = crate::sections::studio::dressed(&world, &c);
            let spirit = all.iter().map(|&i| &world.spirits[i]).find(|x| x.name.eq_ignore_ascii_case(name.trim()) || x.id.eq_ignore_ascii_case(name.trim()));
            let spirit = spirit.with_context(|| format!("there is no spirit called {name}{}", like(name, all.iter().map(|&i| world.spirits[i].name.as_str()))))?;
            crate::sections::studio::dress_as(&mut kid, spirit, &c);
        }
        if s.starter {
            closet::starter(&mut kid);
        }
        for name in &s.wear {
            let item = self.garment(&c, name)?;
            // As in the app: the dyes of a slot belong to the piece that was there.
            closet::wear(&mut kid, item);
        }
        for slot in &s.take_off {
            let slot = named("slot", slot, &OutfitSlot::ALL, |s| s.label())?;
            match closet::nothing(&c, slot) {
                Some(none) => closet::wear(&mut kid, none),
                None => {
                    kid.outfit.items.remove(&slot);
                    kid.outfit.primary.remove(&slot);
                    kid.outfit.secondary.remove(&slot);
                }
            }
        }
        for (slot, dyes) in &s.dye {
            let slot = named("slot", slot, &OutfitSlot::ALL, |s| s.label())?;
            ensure!(dyes.len() <= 2, "a dye is one or two colours; none takes the dye off");
            kid.outfit.primary.remove(&slot);
            kid.outfit.secondary.remove(&slot);
            if let Some(d) = dyes.first() {
                kid.outfit.primary.insert(slot, dye_colour(&c, d)?);
            }
            if let Some(d) = dyes.get(1) {
                kid.outfit.secondary.insert(slot, dye_colour(&c, d)?);
            }
        }
        if let Some(cape) = &s.cape {
            let level = cape.level.unwrap_or(kid.cape.level);
            ensure!(level <= CapeLevel::MAX, "a cape has levels 0 to {}", CapeLevel::MAX);
            kid.cape = CapeLevel { level };
        }
        if let Some(h) = s.height {
            kid.height = finite("height", h, -2.0, 2.0)?;
        }
        kid.chibi = s.chibi.unwrap_or(kid.chibi);
        if let Some(p) = &s.at {
            kid.at.offset = self.place(scene, p, kid.at.offset[1])?;
        }
        if let Some(f) = s.facing {
            kid.at.yaw_deg = finite("facing", f, -360.0, 360.0)?;
        }
        if let Some(e) = &s.emote {
            let pick = self.emote_at(e, s.level)?;
            (kid.play.label, kid.play.clips, kid.play.effects) = (pick.label, pick.clips, pick.effects);
        }
        let told = format!("{} ({}) stands at {}, facing {:.0}\u{b0}, wearing:{}", kid.name, kid.id, at(kid.at.offset.into()), kid.at.yaw_deg, Self::outfit_text(&c, &kid));
        let into = self.scene_mut(scene)?;
        match into.kids.iter_mut().find(|k| k.id == kid.id) {
            Some(k) => *k = kid,
            None => {
                if into.kids.is_empty() {
                    into.active = kid.id;
                }
                into.kids.push(kid);
            }
        }
        Ok(told.into())
    }

    pub fn set_prop(&mut self, s: SetProp) -> Result<Reply> {
        let scene = self.scene_id(&s.scene)?;
        self.ready(scene)?;
        let i = match &s.prop {
            Some(r) => Some(self.prop(scene, r)?),
            None => None,
        };
        let mut p = match i {
            Some(i) => self.scene(scene)?.props[i].clone(),
            None => {
                let mesh = s.mesh.as_ref().context("a new prop needs a mesh from find")?;
                let item = self.lib.items.as_ref().and_then(|i| i.all().iter().find(|i| i.id.eq_ignore_ascii_case(mesh)));
                let made = item.map(|it| fresh(it, Vec3::ZERO, towards(it, 0.0)));
                let made = made.or_else(|| match self.lib.stage_meshes.iter().find(|m| m.name.eq_ignore_ascii_case(mesh)) {
                    Some(e) => Some(scenery(e, &self.lib.world_textures, [0.0; 3])),
                    None => self.lib.outfits.as_ref().and_then(|c| closet_prop(mesh, c, [0.0; 3])),
                });
                made.with_context(|| format!("there is no prop called {mesh}; search with find"))?
            }
        };
        match &s.at {
            Some(to) => p.offset = self.place(scene, to, p.offset[1])?,
            None => ensure!(i.is_some(), "a new prop needs a place, `at`"),
        }
        if s.name.is_some() {
            p.label = s.name;
        }
        if let Some(t) = s.turn {
            let t = finite("turn", t, -360.0, 360.0)?;
            let item = p.item.as_ref().and_then(|i| self.lib.items.as_ref()?.get(&i.name));
            match item {
                Some(it) => set_turn(&mut p, towards(it, t) * items::start(it.turn)),
                None => p.rot_y_deg = t,
            }
        }
        if let Some(h) = s.height {
            ensure!(p.item.is_none(), "items have one size, the game's own");
            p.target_height = Some(finite("height", h, 0.05, 5000.0)?);
        }
        if let Some(t) = &s.tint {
            p.tint = colour(t)?;
        }
        let props = &mut self.scene_mut(scene)?.props;
        let i = i.unwrap_or(props.len());
        let told = format!("Prop {} ({}) is at {}.", i + 1, crate::stage::place::prop_name(&p), at(p.offset.into()));
        if i < props.len() { props[i] = p } else { props.push(p) }
        Ok(told.into())
    }

    /// Where a prop is in its scene's list. Props have no ids; they count from 1.
    fn prop(&self, scene: u64, r: &Ref) -> Result<usize> {
        let names: Vec<String> = self.scene(scene)?.props.iter().map(crate::stage::place::prop_name).collect();
        Ok(r.pick("prop", names.iter().enumerate().map(|(i, n)| (i as u64 + 1, n.as_str())))? as usize - 1)
    }

    pub fn set_title(&mut self, s: SetTitle) -> Result<Reply> {
        let film = &mut self.project.film;
        let mut t = match s.title {
            Some(id) => film.title(id).with_context(|| format!("there is no title {id}"))?.clone(),
            None => {
                ensure!(s.text.is_some() && s.start.is_some(), "a new title needs text and start");
                Title::new(film.new_id(), 0.0)
            }
        };
        if let Some(p) = s.place {
            t.place = match p.to_lowercase().as_str() {
                "centre" | "center" => TitlePlace::Centre,
                _ => named("place", &p, &TitlePlace::ALL, TitlePlace::label)?,
            };
            // Captions are read, titles are looked at.
            if s.title.is_none() && t.place == TitlePlace::Caption {
                t.size = 0.045;
            }
        }
        t.text = s.text.unwrap_or(t.text);
        t.under = s.under.unwrap_or(t.under);
        t.start = finite("start", s.start.unwrap_or(t.start), 0.0, 36_000.0)?;
        t.secs = finite("secs", s.secs.unwrap_or(t.secs), 0.1, 3600.0)?;
        t.size = finite("size", s.size.unwrap_or(t.size), 0.015, 0.4)?;
        t.fade = finite("fade", s.fade.unwrap_or(t.fade), 0.0, 30.0)?;
        if let Some(c) = s.color {
            t.color = colour(&c)?;
        }
        let told = format!("Title {} shows \u{201c}{}\u{201d} from {:.1} to {:.1} s.{}", t.id, t.text, t.start, t.start + t.secs, if t.start + t.secs > film.secs() { format!(" The film ends at {:.1} s.", film.secs()) } else { String::new() });
        match film.titles.iter_mut().find(|x| x.id == t.id) {
            Some(x) => *x = t,
            None => film.titles.push(t),
        }
        Ok(told.into())
    }

    /// A sound by `Bank/name`, or a file of the user's; with its length.
    fn sound(&mut self, game: &Option<String>, file: &Option<PathBuf>, sheet: bool) -> Result<(SoundSource, String, f32)> {
        if sheet {
            ensure!(game.is_none() && file.is_none(), "give one of `sheet`, `game` and `file`");
            return self.sheet_sound();
        }
        match (game, file) {
            (Some(g), None) => {
                let index = self.lib.sounds.as_ref().context("the sounds are not there")?;
                let (bank, name) = g.trim().split_once('/').with_context(|| format!("{g} is not Bank/name as find lists it"))?;
                let i = index.find(bank, name).with_context(|| format!("there is no sound {g}; search with find"))?;
                Ok((SoundSource::Game { bank: bank.into(), name: name.into() }, name.into(), index.sounds[i].info.duration_secs() as f32))
            }
            (None, Some(f)) => {
                ensure!(f.is_absolute() && f.is_file(), "{} is not a file; give the full path", f.display());
                let source = SoundSource::File(f.clone());
                let s = self.pool.load(&audio::Want::plain(crate::core::audio::source(&source)), None, &Progress::default())?;
                Ok((source, f.file_stem().unwrap_or_default().to_string_lossy().into_owned(), s.peaks.secs() as f32))
            }
            _ => bail!("give one of `game`, `file` and `sheet`"),
        }
    }

    pub fn set_sound(&mut self, s: SetSound) -> Result<Reply> {
        let mut c = match s.sound {
            Some(id) => self.project.film.sound(id).with_context(|| format!("there is no sound {id}"))?.clone(),
            None => {
                let (source, label, secs) = self.sound(&s.game, &s.file, s.sheet)?;
                let id = self.project.film.new_id();
                SoundClip { id, start: 0.0, trim: 0.0, secs, label, source, volume: 1.0, fade_in: 0.0, fade_out: 0.0, looping: false, effects: None }
            }
        };
        let full = c.secs;
        c.start = finite("start", s.start.unwrap_or(c.start), 0.0, 36_000.0)?;
        c.trim = finite("trim", s.trim.unwrap_or(c.trim), 0.0, 36_000.0)?;
        c.looping = s.looping.unwrap_or(c.looping);
        let left = if s.sound.is_none() && s.trim.is_some() { (full - c.trim).max(0.1) } else { full };
        c.secs = finite("secs", s.secs.unwrap_or(left), 0.05, 36_000.0)?;
        c.volume = finite("volume", s.volume.unwrap_or(c.volume), 0.0, 4.0)?;
        c.fade_in = finite("fade_in", s.fade_in.unwrap_or(c.fade_in), 0.0, 600.0)?;
        c.fade_out = finite("fade_out", s.fade_out.unwrap_or(c.fade_out), 0.0, 600.0)?;
        let mut told = format!("Sound {} ({}) plays from {:.1} to {:.1} s.", c.id, c.label, c.start, c.start + c.secs);
        if s.sound.is_none() && !c.looping && c.secs > full - c.trim + 0.05 {
            let _ = write!(told, " It is only {:.1} s long after the trim, so it falls silent; set loop to repeat it.", full - c.trim);
        }
        let film = &mut self.project.film;
        if let Some(x) = film.sound_mut(c.id) {
            let id = c.id;
            *x = c;
            film.untangle(id);
        } else {
            film.place_sound(c);
        }
        Ok(told.into())
    }

    /// How loud a sound is as it goes on, so that cuts can fall on the music.
    pub fn listen(&mut self, l: Listen) -> Result<Reply> {
        if l.sheet {
            ensure!(l.game.is_none() && l.file.is_none(), "give one of `sheet`, `game` and `file`");
            return self.listen_sheet();
        }
        let (source, label, secs) = self.sound(&l.game, &l.file, false)?;
        let want = audio::Want::plain(crate::core::audio::source(&source));
        let s = self.pool.load(&want, self.lib.sounds.as_deref(), &Progress::default())?;
        Ok(loudness(&label, secs, &s.peaks).into())
    }

    pub fn remove(&mut self, r: Remove) -> Result<Reply> {
        let id = |w: &Ref| match w {
            Ref::Id(i) => Ok(*i),
            Ref::Name(n) => n.parse().with_context(|| format!("give the number instead of {n}")),
        };
        match r.what {
            Thing::Scene => {
                let s = self.scene_id(&r.which)?;
                self.project.film.remove_scene(s);
                self.project.scenes.retain(|x| x.id != s);
                if let Some(first) = self.project.scenes.first().filter(|_| self.project.open == s) {
                    self.project.open = first.id;
                }
            }
            Thing::Kid => {
                let s = self.scene_id(r.scene.as_ref().context("name the kid's scene")?)?;
                let k = self.kid_id(s, &r.which)?;
                let scene = self.scene_mut(s)?;
                scene.kids.retain(|x| x.id != k);
                scene.active = scene.kids.first().map_or(0, |k| k.id);
                for shot in &mut self.project.film.shots {
                    shot.roles.retain(|r| r.kid != k);
                    shot.camera.follow.take_if(|f| *f == k);
                    shot.camera.look_at.take_if(|f| *f == k);
                }
            }
            Thing::Prop => {
                let s = self.scene_id(r.scene.as_ref().context("name the prop's scene")?)?;
                let i = self.prop(s, &r.which)?;
                self.scene_mut(s)?.props.remove(i);
            }
            Thing::Shot => {
                let i = self.shot_index(&r.which)?;
                self.project.film.remove_shot(i);
            }
            Thing::Title => {
                let (i, n) = (id(&r.which)?, self.project.film.titles.len());
                self.project.film.titles.retain(|t| t.id != i);
                ensure!(self.project.film.titles.len() < n, "there is no title {i}");
            }
            Thing::Sound => {
                let i = id(&r.which)?;
                ensure!(self.project.film.sound(i).is_some(), "there is no sound {i}");
                for t in &mut self.project.film.sounds {
                    t.clips.retain(|c| c.id != i);
                }
            }
        }
        Ok("Removed.".to_owned().into())
    }

    /// Seconds an emote takes once.
    pub fn emote_length(&mut self, clips: &[film::ClipRef]) -> f32 {
        emote_secs(clips, true, 1.0, &mut self.lib)
    }
}
