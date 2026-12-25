//! What the game has to film with, as lists to choose from.

use super::rpc::Reply;
use super::{Director, Ref};
use crate::sections::studio::emote_levels::{Families, Pick};
use crate::sections::studio::emotes::clips_of;
use crate::stage::clips::{emote_secs, of_entry};
use crate::stage::place::{Kind, can_place, pretty_name};
use crate::stage::play::Gait;
use anyhow::{Context as _, Result, bail, ensure};
use audio::bank::Category;
use data::kid::catalog::{AssetCatalog, OutfitItem};
use film::ClipRef;
use glam::Vec3;
use serde::Deserialize;
use std::collections::BTreeMap;
use std::fmt::Write;

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Find {
    what: What,
    #[serde(default)]
    query: String,
    scene: Option<Ref>,
    /// Nearest to this place first.
    near: Option<Vec<f32>>,
    limit: Option<usize>,
}

#[derive(Clone, Copy, Deserialize)]
#[serde(rename_all = "snake_case")]
enum What {
    Levels,
    Music,
    Emotes,
    Clips,
    Clothes,
    Props,
    Items,
    Sounds,
    Spots,
    Lights,
    Things,
    Instruments,
    Sheets,
    Textures,
    Dyes,
    Spirits,
}

/// Every word of `q` is somewhere in `texts`.
pub(super) fn fits(q: &str, texts: &[&str]) -> bool {
    q.split_whitespace().all(|w| {
        let w = w.to_lowercase();
        texts.iter().any(|t| t.to_lowercase().contains(&w))
    })
}

/// The names most like `q`, to offer when nothing is called that.
pub(super) fn like<'a>(q: &str, all: impl Iterator<Item = &'a str>) -> String {
    let words: Vec<String> = q.to_lowercase().split(|c: char| !c.is_alphanumeric()).filter(|w| w.len() > 2).map(str::to_owned).collect();
    let mut found: Vec<(usize, &str)> = all.map(|n| (words.iter().filter(|w| n.to_lowercase().contains(w.as_str())).count(), n)).filter(|(k, _)| *k > 0).collect();
    found.sort_by_key(|(k, n)| (std::cmp::Reverse(*k), n.len()));
    found.dedup_by(|a, b| a.1 == b.1);
    let best: Vec<&str> = found.into_iter().take(8).map(|(_, n)| n).collect();
    if best.is_empty() { "; search with find".into() } else { format!("; did you mean: {}", best.join(", ")) }
}

pub fn at(p: Vec3) -> String {
    format!("[{:.1}, {:.1}, {:.1}]", p.x, p.y, p.z)
}

pub(super) fn hex(c: [f32; 3]) -> String {
    let [r, g, b] = c.map(|v| (v.clamp(0.0, 1.0) * 255.0).round() as u8);
    format!("#{r:02x}{g:02x}{b:02x}")
}

/// Where a held prop's clips are, as `pack/clip` for `emote`: "; clips: take out p/c, play p/c".
fn held(anims: Option<&data::kid::anim::AnimLibrary>, i: &OutfitItem) -> String {
    let Some(anims) = anims.filter(|_| i.slot == data::kid::catalog::OutfitSlot::Prop) else { return String::new() };
    let clips: Vec<String> = i
        .raw
        .prop_actions()
        .steps()
        .into_iter()
        .filter_map(|(step, name)| anims.kid_clip(name?).map(|e| format!("{} {}/{}", step.to_lowercase(), e.pack_name, e.name)))
        .collect();
    let what = i.raw.prop_use().map_or(String::new(), |u| format!("; {}", u.label().to_lowercase()));
    if clips.is_empty() { what } else { format!("{what}; clips: {}", clips.join(", ")) }
}

/// A list with a note on what was left out.
fn page(lines: Vec<String>, limit: Option<usize>) -> Reply {
    let n = limit.unwrap_or(40).clamp(1, 400);
    let total = lines.len();
    let mut out = if total == 0 { "Nothing found.".to_owned() } else { lines.into_iter().take(n).collect::<Vec<_>>().join("\n") };
    if total > n {
        let _ = write!(out, "\n({n} of {total}; narrow the query or raise the limit)");
    }
    out.into()
}

impl Director {
    pub fn find(&mut self, f: Find) -> Result<Reply> {
        let q = f.query.trim();
        let lines = match f.what {
            What::Levels => self.lib.levels.iter().filter(|l| fits(q, &[&l.id, &l.title, l.realm])).map(|l| format!("{}: {}, {}", l.id, l.title, l.realm)).collect(),
            What::Music => {
                let world = self.lib.world.as_ref().context("the game's levels are not read yet")?;
                let index = self.lib.sounds.as_deref();
                let levels = self.lib.levels.iter().filter(|l| fits(q, &[&l.id, &l.title, l.realm]));
                levels
                    .map(|l| {
                        let tracks = world.sounds.level_music(&l.id);
                        let list: Vec<String> = tracks
                            .iter()
                            .map(|t| {
                                let how = if t.auto { format!("{}, starts by itself", t.kind.label().to_lowercase()) } else { t.kind.label().to_lowercase() };
                                // As `set_sound` takes it, so that a film can have the level's own music.
                                let sound = index.and_then(|i| i.sounds_of(&t.path).first().map(|&s| (s, i)));
                                let sound = sound.map_or(String::new(), |(s, i)| format!("; {}/{}, {:.0} s", i.groups[i.sounds[s].group].name, i.sounds[s].info.name, i.sounds[s].info.duration_secs()));
                                format!("{} ({how}{sound})", t.label)
                            })
                            .collect();
                        let none = if list.is_empty() { "no music of its own".to_owned() } else { list.join(", ") };
                        let plays = tracks.first().filter(|t| t.is_ambient()).map_or("", |_| " [the first plays while the level is open in the app]");
                        format!("{}: {none}{plays}", l.id)
                    })
                    .collect()
            }
            What::Emotes => {
                let items = self.lib.anims.as_ref().map(|a| a.browser_items.clone()).unwrap_or_default();
                let families = Families::build(&self.lib);
                let found: Vec<_> = items.iter().filter(|i| fits(q, &[i.display_name(), i.category().label()])).collect();
                let full = found.len() <= f.limit.unwrap_or(40);
                let own: Vec<String> = self.project.animations.iter().filter(|m| fits(q, &[&m.name, "own"])).map(|m| format!("{} (the person's own animation, {:.1} s)", m.name, m.secs())).collect();
                let found: Vec<String> = found
                    .into_iter()
                    .map(|i| {
                        // Lengths need the clips themselves, which takes a while for hundreds.
                        let secs = match full.then(|| emote_secs(&clips_of(i), true, 1.0, &mut self.lib)) {
                            Some(s) if s > 0.15 => format!(", {s:.1} s"),
                            Some(_) => ", a pose".into(),
                            None => String::new(),
                        };
                        // Some names are there more than once.
                        let before = items.iter().take_while(|x| !std::ptr::eq(*x, i)).filter(|x| x.display_name().eq_ignore_ascii_case(i.display_name())).count();
                        let nth = if before > 0 { format!(" #{}", before + 1) } else { String::new() };
                        let levels = families.as_ref().and_then(|f| f.of(i)).map(|f| format!(", levels {}", f.describe())).unwrap_or_default();
                        format!("{}{nth} ({}{secs}{levels})", i.display_name(), i.category().label())
                    })
                    .collect();
                own.into_iter().chain(found).collect()
            }
            What::Clips => {
                let all = self.lib.anims.as_ref().map(|a| a.all_entries.as_slice()).unwrap_or_default();
                all.iter().filter(|e| fits(q, &[&e.pack_name, &e.name, &e.display_name])).map(|e| format!("{}/{}{}", e.pack_name, e.name, if e.is_loop { " (loops)" } else { "" })).collect()
            }
            What::Clothes => {
                let c = self.lib.outfits.as_ref().context("the closet is not there")?;
                let slot = |i: &OutfitItem| format!("{:?}", i.slot);
                let anims = self.lib.anims.as_ref();
                c.items.iter().filter(|i| fits(q, &[&i.name, &i.display_name, &i.season_label, &slot(i), i.slot.label()])).map(|i| {
                    let dye = if i.raw.dyeable_primary || i.raw.dyeable_secondary { ", takes dye" } else { "" };
                    let hidden = if i.raw.in_closet { "" } else { ", not in the closet" };
                    format!("{}: {} ({}, {}, {}{dye}{hidden}){}", i.name, i.display_name, slot(i), i.season_label, hex(i.swatch_rgb), held(anims, i))
                }).collect()
            }
            What::Props => {
                let set = self.lib.stage_meshes.iter().filter(|m| fits(q, &[&m.name, &pretty_name(&m.name), Kind::of(&m.name).label()])).map(|m| format!("{} ({})", m.name, Kind::of(&m.name).label()));
                let closet = self.lib.outfits.iter().flat_map(|c| &c.items).filter(|i| can_place(i) && fits(q, &[&i.name, &i.display_name, "closet"])).map(|i| format!("{}: {} (from the closet)", i.name, i.display_name));
                set.chain(closet).collect()
            }
            What::Items => {
                let items = self.lib.items.as_ref().context("the list of items is not there")?;
                let wall = |i: &items::Item| if i.wall { ", for walls" } else { "" };
                items.all().iter().filter(|i| fits(q, &[&i.id, &i.title, i.shelf.label()])).map(|i| format!("{}: {} ({}{})", i.id, i.title, i.shelf.label().to_lowercase(), wall(i))).collect()
            }
            What::Sounds => {
                let i = self.lib.sounds.as_ref().context("the sounds are not there")?;
                let mut seen = std::collections::HashSet::new();
                let found = i.sounds.iter().filter(|s| s.playable()).filter_map(|s| {
                    let g = &i.groups[s.group];
                    let kind = s.category.label();
                    (fits(q, &[&g.name, &s.info.name, g.realm(), kind]) && seen.insert((g.name.as_str(), s.info.name.as_str()))).then_some((s, g))
                });
                let mut found: Vec<_> = found.collect();
                // Long music first: that is what most films look for.
                found.sort_by(|(a, _), (b, _)| (a.category != Category::Music).cmp(&(b.category != Category::Music)).then(b.info.duration_secs().total_cmp(&a.info.duration_secs())));
                found.into_iter().map(|(s, g)| format!("{}/{} ({}, {}, {:.1} s)", g.name, s.info.name, s.category.label(), g.realm(), s.info.duration_secs())).collect()
            }
            What::Instruments => {
                let all = self.instruments()?;
                all.list
                    .iter()
                    .filter(|i| fits(q, &[&i.id, &i.title, &i.looks.iter().map(|l| format!("{} {}", l.name, l.season)).collect::<Vec<_>>().join(" ")]))
                    .map(|i| {
                        let range = match (i.note(0, 0), i.note(i.pad.keys() - 1, 0)) {
                            (Some(a), Some(b)) => format!(", {} to {} in C", music::pad::note_name(a), music::pad::note_name(b)),
                            _ => ", no pitches".into(),
                        };
                        let from: Vec<&str> = i.looks.iter().map(|l| l.name.as_str()).take(2).collect();
                        let from = if from.is_empty() { ", not in anybody's hands".to_owned() } else { format!(", from {}", from.join(", ")) };
                        format!("{}: {} ({} keys, {}{range}{from})", i.id, i.title, i.pad.keys(), if i.sustain { "holds a note while the key is down" } else { "rings out by itself" })
                    })
                    .collect()
            }
            What::Sheets => {
                let line = |s: &music::Sheet, kind: &str| format!("{} ({kind}; {})", s.name, crate::sections::music::shelf::describe(s));
                let mine = crate::sections::music::shelf::read_folder(&crate::sections::music::shelf::folder()).into_iter().map(|e| format!("{} (yours; {})", e.name, e.note));
                let project = self.project.sheets.iter().map(|p| line(&p.sheet, "in the project"));
                let tunes = music::tunes::all().into_iter().map(|t| line(&t, "a tune to begin with"));
                mine.chain(project).chain(tunes).filter(|l| fits(q, &[l])).collect()
            }
            What::Textures => self.texture_lines(q)?,
            What::Spirits => {
                let world = self.lib.world.clone().context("the game's lists are not there")?;
                let c = self.lib.outfits.clone().context("the closet is not there")?;
                crate::sections::studio::dressed(&world, &c)
                    .into_iter()
                    .map(|i| &world.spirits[i])
                    .filter_map(|s| {
                        let season = world.season(&s.season).map_or(String::new(), |x| format!(", {}", x.name));
                        let place = s.levels.first().and_then(|l| self.lib.level(l)).map_or(String::new(), |l| format!(", found in {}", l.title));
                        let teaches = s.teaches.as_ref().map_or(String::new(), |l| format!(", teaches {}", world.strings.emote_name(&s.id).unwrap_or_else(|| l.label())));
                        let map = world.constellations.iter().find(|m| m.stars.iter().any(|x| x.item == s.id)).and_then(|m| world.strings.plain(&m.key)).map_or(String::new(), |m| format!(", on the star map {m}"));
                        let line = format!("{} ({:?}{season}{place}{teaches}{map}; height {:.1})", s.name, s.role, s.height);
                        fits(q, &[&line]).then_some(line)
                    })
                    .collect()
            }
            What::Dyes => {
                let c = self.lib.outfits.as_ref().context("the closet is not there")?;
                let name = crate::sections::studio::tiles::dye_name;
                c.dye_colors.iter().filter(|d| fits(q, &[&name(d)])).map(|d| format!("{}: {}", name(d), hex(d.rgb()))).collect()
            }
            What::Spots => {
                let id = self.on_stage(&f, "spots")?;
                let level = self.scene(id)?.level.as_ref().map(|l| l.id.clone()).context("that scene has no level")?;
                let origin = self.stage.level_origin().context("the level is not there")?;
                let to = data::scene::level_to_studio(origin.into());
                let world = self.lib.world.clone().context("the game's lists are not there")?;
                let near = f.near.as_deref().map(|p| self.place(id, p, 0.0)).transpose()?.map(Vec3::from);
                let mut spots: Vec<_> = world.spots_in(&level).filter(|s| fits(q, &[&s.label, s.kind.label()])).map(|s| (to.transform_point3(s.pos), s)).collect();
                if let Some(n) = near {
                    spots.sort_by(|a, b| a.0.distance(n).total_cmp(&b.0.distance(n)));
                }
                spots.into_iter().map(|(eye, s)| format!("{} ({}): eye {}, target {}, lens {:.0}", s.label, s.kind.label(), at(eye), at(eye + s.look * 40.0), render::camera::fov_to_focal_mm(s.fov.clamp(8.0, 100.0)))).collect()
            }
            What::Lights => {
                let id = self.on_stage(&f, "lights")?;
                ensure!(self.scene(id)?.level.is_some(), "that scene has no level; its light is set with `lighting`");
                let c = self.stage.render.level.choices().context("the level has no lights of its own")?;
                c.presets.iter().filter(|(n, _)| fits(q, &[n])).map(|(n, e)| format!("{n}: sun {:.0}\u{b0} high towards {:.0}\u{b0}, fog {:.2}", e.sun_elevation, e.sun_azimuth, e.fog_density)).collect()
            }
            What::Things => {
                let id = self.on_stage(&f, "things")?;
                let near = match &f.near {
                    Some(p) => self.place(id, p, 0.0)?,
                    None => self.stage.start_spot().unwrap_or_default(),
                };
                let things = self.stage.things();
                let mut found: BTreeMap<String, Vec<(f32, String)>> = BTreeMap::new();
                for (name, lo, hi) in things.iter().filter(|(n, ..)| fits(q, &[n, &pretty_name(n)])) {
                    let (mid, size) = ((*lo + *hi) * 0.5, *hi - *lo);
                    let gap = Vec3::from(near).clamp(*lo, *hi).distance(near.into());
                    found.entry(name.clone()).or_default().push((gap, format!("{} {:.0}x{:.0}x{:.0}, {gap:.0} away", at(Vec3::new(mid.x, lo.y, mid.z)), size.x, size.y, size.z)));
                }
                let mut rows: Vec<(f32, String)> = found
                    .into_iter()
                    .map(|(name, mut all)| {
                        all.sort_by(|a, b| a.0.total_cmp(&b.0));
                        let more = if all.len() > 3 { format!(" and {} more", all.len() - 3) } else { String::new() };
                        (all[0].0, format!("{name}: {}{more}", all.iter().take(3).map(|a| a.1.as_str()).collect::<Vec<_>>().join("; ")))
                    })
                    .collect();
                rows.sort_by(|a, b| a.0.total_cmp(&b.0));
                rows.into_iter().map(|r| r.1).collect()
            }
        };
        Ok(page(lines, f.limit))
    }

    /// The scene a search is about, loaded.
    fn on_stage(&mut self, f: &Find, what: &str) -> Result<u64> {
        let r = f.scene.clone().with_context(|| format!("{what} belong to a level: name the scene"))?;
        let id = self.scene_id(&r)?;
        self.ready(id)?;
        Ok(id)
    }

    /// A piece of clothing by the game's name for it or the one people know.
    pub fn garment<'a>(&self, c: &'a AssetCatalog, name: &str) -> Result<&'a OutfitItem> {
        if let Some(i) = c.by_name.get(name.trim()).and_then(|i| c.items.get(*i)) {
            return Ok(i);
        }
        let same: Vec<&OutfitItem> = c.items.iter().filter(|i| i.display_name.eq_ignore_ascii_case(name.trim()) || i.name.eq_ignore_ascii_case(name.trim())).collect();
        match same[..] {
            [one] => Ok(one),
            [] => bail!("there is no piece called {name}{}", like(name, c.items.iter().map(|i| i.name.as_str()))),
            _ => bail!("several pieces are called {name}: {}", same.iter().map(|i| i.name.as_str()).collect::<Vec<_>>().join(", ")),
        }
    }

    /// An emote at a level: 1 to 4, of those it has. The odd levels are the animations as they are,
    /// the even ones the same with particle effects. Left out, it is the level its name stands for:
    /// the animation as it is for an emote with levels, and with its effects for anything else.
    pub fn emote_at(&self, name: &str, level: Option<u8>) -> Result<Pick> {
        let (label, clips) = self.emote(name)?;
        let families = Families::build(&self.lib);
        let family = families.as_ref().zip(clips.last()).and_then(|(f, c)| f.of_clip(&c.pack, &c.name));
        match (family, level) {
            (Some(f), Some(n)) => f.pick(n).with_context(|| format!("{label} has levels {}", f.describe())),
            (Some(_), None) => Ok(Pick { label, clips, effects: false }),
            (None, Some(_)) => bail!("{label} has no levels; leave `level` out"),
            (None, None) => Ok(Pick { label, clips, effects: true }),
        }
    }

    /// An emote's name as the app shows it, and its clips. Also takes `pack/clip`, and the ways of
    /// moving about by their plain names.
    pub fn emote(&self, name: &str) -> Result<(String, Vec<ClipRef>)> {
        let name = name.trim();
        let lib = self.lib.anims.as_ref().context("the emotes are not there")?;
        if let Some((pack, clip)) = name.split_once('/') {
            let e = lib.all_entries.iter().find(|e| e.pack_name == pack && e.name == clip);
            let e = e.with_context(|| format!("there is no clip {name}{}", like(clip, lib.all_entries.iter().map(|e| e.name.as_str()))))?;
            return Ok((e.display_name.clone(), vec![of_entry(e)]));
        }
        if let Some((own, clip)) = self.lib.own().find(|(n, _)| n.eq_ignore_ascii_case(name)) {
            return Ok((own.to_owned(), vec![clip]));
        }
        // "Cry #2" is the second of that name.
        let (plain, nth) = name.rsplit_once(" #").and_then(|(p, n)| Some((p, n.parse::<usize>().ok()?.checked_sub(1)?))).unwrap_or((name, 0));
        if let Some(i) = lib.browser_items.iter().filter(|i| i.display_name().eq_ignore_ascii_case(plain)).nth(nth) {
            return Ok((i.display_name().to_owned(), clips_of(i)));
        }
        let gait = match name.to_lowercase().as_str() {
            "stand" | "idle" => Some(Gait::Idle),
            "walk" => Some(Gait::Walk),
            "jog" => Some(Gait::Jog),
            "run" => Some(Gait::Run),
            "jump" => Some(Gait::Jump),
            "flap" => Some(Gait::Flap),
            "glide" | "fly" => Some(Gait::Glide),
            "dive" => Some(Gait::Dive),
            _ => None,
        };
        if let Some(c) = gait.and_then(|g| self.lib.gaits.clip(g)) {
            return Ok((name.to_owned(), vec![c.clone()]));
        }
        bail!("there is no emote called {name}{}", like(name, lib.browser_items.iter().map(|i| i.display_name())))
    }
}
