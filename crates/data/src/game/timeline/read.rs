//! From a level's objects to its timelines.

use super::{Camera, Fade, Place, Stance, Step, Timeline, What, Who};
use crate::game::events::{Made, fade, refs};
use crate::game::tgcl::{Fields, FieldsExt, Object};
use crate::world::camera_spots::{self, CameraSpot, Focus};
use glam::{Mat4, Quat, Vec3};
use std::collections::HashSet;

/// The classes [`read`] looks at besides those a level reads anyway.
pub const CLASSES: &[&str] = &[
    "Timeline",
    "SnapToCam",
    "CameraKeyFrame",
    "Rail",
    "AvatarPlayEmote",
    "AvatarPlayEmoteLoop",
    "PlayAvatarAnimSeq",
    "Npc_PlayAnim",
    "AvatarSetStance",
    "AvatarSetPos",
    "AvatarGrindToPos",
    "AvatarGrindToMarker",
    "AvatarLookAt",
    "Npc_Teleport",
    "Npc_Appear",
    "Npc_Turn",
    "Npc_LookAtObject",
    "TransformObject",
    "MoveObjectAlongRail",
    "PlaySound2D",
    "PlaySound3D",
    "SoundEmitter",
    "PlayMusic",
    "DialogHintTimed",
    "Npc_Chat",
    "DisplayTextStandard",
    "AvatarSpeak",
    "DisplayTitleCard",
    "DisplayText",
    "Npc",
    "Npc_GoToSkyAsStar",
    "Npc_ComeFromSkyAsStar",
    "TransformNpc",
    "Npc_WalkTo",
    "Npc_SetDef",
    "Npc_Hide",
];

/// Things of a level that a timeline may switch on and off and that the app does not draw. Setting
/// one of them off from a timeline switches it on, as for objects the app does draw.
const THINGS: &[&str] = &[
    "Emitter", "Marker", "BirdV2", "BirdFlock", "LevelMesh", "LensFlare", "LensFlair", "PointLight", "Wind", "CameraGuide",
    "PlaceLevelPlaceable", "PlacePlaceablePickup", "LevelInstanceModel", "BoomCone", "Jellyfish", "Crab", "MeditationArea",
    "BouncyBalloon", "SpawnMotes", "Portal", "Rail", "FlowerPatch", "ShowHUDInWorld", "CameraKeyFrame", "Brushstrokes",
    "StarFallShower", "FireWorkShow", "FireworkRocket", "FireworkBurst", "GerstnerWave", "Water", "Flame", "CandleObject",
];

/// Steps one timeline may have at most; chains of thousands are groups of things, not of steps.
const MOST_STEPS: usize = 8192;
/// Timelines started by timelines, at most this deep.
const MOST_NESTED: usize = 4;
/// `Delay` in frames counts these to the second.
const DELAY_FRAMES: f32 = 30.0;

/// Every timeline of a level, in file order. `made` says which nodes became which of the level's
/// objects and areas.
pub fn read(nodes: &[Object], made: &Made) -> Vec<Timeline> {
    nodes.iter().enumerate().filter(|(_, o)| o.class == "Timeline").map(|(n, o)| timeline(nodes, made, n, &o.fields)).collect()
}

fn timeline(nodes: &[Object], made: &Made, node: usize, f: &Fields) -> Timeline {
    let id = f.str("debugName").unwrap_or("").trim().to_owned();
    let secs = f.f32("duration").unwrap_or(0.0).max(0.0);
    let fade_of = |on: &str, down: &str, hold: &str, up: &str, kind: &str| {
        f.bool(on).unwrap_or(false).then(|| Fade {
            down: f.f32(down).unwrap_or(0.0).max(0.0),
            hold: f.f32(hold).unwrap_or(0.0).max(0.0),
            up: f.f32(up).unwrap_or(0.0).max(0.0),
            white: f.u8(kind) == Some(1),
        })
    };
    let mut walk = Walk { nodes, made, out: Vec::new(), taken: HashSet::new(), until: secs };
    walk.timeline(node, 0.0, 0);
    let mut steps = walk.out;
    steps.sort_by(|a, b| a.at.total_cmp(&b.at));
    Timeline {
        node,
        name: super::readable(&id),
        id,
        secs,
        looping: f.bool("loop").unwrap_or(false),
        cutscene: f.u8("timelinePreset") == Some(1),
        skippable: f.bool("skippable").unwrap_or(false),
        holds_player: f.bool("avatarHijack").unwrap_or(false) || f.bool("disableInput").unwrap_or(false),
        hides_player: f.bool("hideLocal").unwrap_or(false),
        fade_in: fade_of("beginFade", "beginFadeOut", "beginFadeDur", "beginFadeIn", "beginFadeType"),
        fade_out: fade_of("endFade", "endFadeOut", "endFadeDur", "endFadeIn", "endFadeType"),
        steps: merge(steps),
    }
}

/// Things switched at one time by one step are one step.
fn merge(steps: Vec<Step>) -> Vec<Step> {
    let mut out: Vec<Step> = Vec::with_capacity(steps.len());
    for s in steps {
        if let Some(last) = out.last_mut()
            && last.at == s.at
        {
            match (&mut last.what, &s.what) {
                (What::Show { objects, on }, What::Show { objects: more, on: same }) if on == same => {
                    objects.extend(more);
                    continue;
                }
                (What::Light { areas, on }, What::Light { areas: more, on: same }) if on == same => {
                    areas.extend(more);
                    continue;
                }
                (What::Switch { class, count, on }, What::Switch { class: other, count: more, on: same }) if class == other && on == same => {
                    *count += more;
                    continue;
                }
                _ => {}
            }
        }
        out.push(s);
    }
    for s in &mut out {
        if let What::Show { objects: list, .. } | What::Light { areas: list, .. } = &mut s.what {
            list.sort_unstable();
            list.dedup();
        }
    }
    out
}

struct Walk<'a> {
    nodes: &'a [Object],
    made: &'a Made,
    out: Vec<Step>,
    /// Nodes set off, at a time in milliseconds: chains can lead back to where they began.
    taken: HashSet<(usize, i64, bool)>,
    /// Steps after this are past the end of the timeline.
    until: f32,
}

impl Walk<'_> {
    fn push(&mut self, at: f32, what: What) {
        if self.out.len() < MOST_STEPS {
            self.out.push(Step { at, what });
        }
    }

    fn timeline(&mut self, node: usize, from: f32, depth: usize) {
        let Some(f) = self.nodes.get(node).map(|o| &o.fields) else { return };
        let mut items: Vec<(f32, usize)> = f.array("timeNodes").iter().flat_map(|e| {
            let at = e.f32("time").unwrap_or(0.0).max(0.0);
            refs(e, "object").into_iter().map(move |n| (at, n))
        }).collect();
        items.sort_by(|a, b| a.0.total_cmp(&b.0));
        for (at, n) in items {
            self.set_off(n, from + at, true, depth);
        }
    }

    /// Sets off node `n` at `at`: switches a thing on or off, or does a step's work.
    fn set_off(&mut self, n: usize, at: f32, on: bool, depth: usize) {
        let mut next = vec![(n, at, on)];
        while let Some((n, at, on)) = next.pop() {
            if at > self.until + 1e-3 || self.out.len() >= MOST_STEPS {
                continue;
            }
            let Some(node) = self.nodes.get(n) else { continue };
            if let Some(objects) = self.made.objects.get(&n) {
                self.push(at, What::Show { objects: objects.clone(), on });
                continue;
            }
            if let Some(area) = self.made.areas.get(&n) {
                self.push(at, What::Light { areas: vec![*area], on });
                continue;
            }
            if !self.taken.insert((n, (at * 1000.0).round() as i64, on)) {
                continue;
            }
            if node.class == "Npc" {
                self.push(at, What::Appear { who: Who::Npc { node: n, def: self.def_of(n) }, on });
                continue;
            }
            if THINGS.contains(&node.class.as_str()) {
                self.push(at, What::Switch { class: node.class.clone(), count: 1, on });
                continue;
            }
            let f = &node.fields;
            let mut go = |field: &str, at: f32, on: bool| next.extend(refs(f, field).into_iter().rev().map(|n| (n, at, on)));
            match node.class.as_str() {
                "Clump" => go("data", at, on),
                // Switching a step off only keeps it from being taken.
                _ if !on => {}
                "Enable" => go("objects", at, f.bool("enable").unwrap_or(true)),
                "Delay" => {
                    let d = f.f32("delay").unwrap_or(0.0).max(0.0);
                    let d = if f.bool("useFrames") == Some(true) { d / DELAY_FRAMES } else { d };
                    go("events", at + d, true);
                }
                "IfEnabled" => {
                    let wanted = !f.bool("triggerOnDisabled").unwrap_or(false);
                    let there = self.there(&refs(f, "areTheseObjectsEnabled"));
                    go(if there == wanted { "events" } else { "inverseEvents" }, at, true);
                }
                "Timeline" if depth < MOST_NESTED => self.timeline(n, at, depth + 1),
                "SnapToCam" => {
                    let camera = self.camera(f);
                    if camera.secs > 0.0 {
                        go("onFinishedEvents", at + camera.secs, true);
                    }
                    self.push(at, What::Camera(camera));
                }
                "SetMeshShaderParam" => match fade(f) {
                    Some(hidden) => {
                        let objects = self.members(&refs(f, "meshes")).into_iter().filter_map(|m| self.made.objects.get(&m)).flatten().copied().collect();
                        self.push(at, What::Show { objects, on: !hidden });
                    }
                    None => self.push(at, What::Other(n)),
                },
                "SetFlame" => {
                    let lit = f.bool("lit").unwrap_or(true);
                    let objects = self.members(&refs(f, "flames")).into_iter().filter_map(|m| self.made.flames.get(&m)).copied().collect();
                    self.push(at, What::Show { objects, on: lit });
                }
                class => match self.step(class, f) {
                    Some(list) => {
                        for what in list {
                            self.push(at, what);
                        }
                    }
                    None => self.push(at, What::Other(n)),
                },
            }
        }
    }

    /// One step for each character of a group (`npcs`).
    fn each_npc(&self, f: &Fields, what: impl Fn(Who) -> What) -> Option<Vec<What>> {
        let all: Vec<What> = self.members(&refs(f, "npcs")).into_iter().filter(|&n| self.nodes[n].class == "Npc").map(|node| what(Who::Npc { node, def: self.def_of(node) })).collect();
        (!all.is_empty()).then_some(all)
    }

    /// What is in these nodes once groups are opened.
    fn members(&self, of: &[usize]) -> Vec<usize> {
        let (mut open, mut seen, mut out) = (of.to_vec(), HashSet::new(), Vec::new());
        while let Some(n) = open.pop() {
            match self.nodes.get(n) {
                Some(o) if !seen.insert(n) || o.class.is_empty() => {}
                Some(o) if o.class == "Clump" => open.extend(refs(&o.fields, "data")),
                Some(_) => out.push(n),
                None => {}
            }
        }
        out
    }

    /// The level objects among these nodes and their groups.
    fn objects(&self, of: &[usize]) -> Vec<usize> {
        self.members(of).into_iter().filter_map(|m| self.made.objects.get(&m)).flatten().copied().collect()
    }

    /// Whether all of these are there as the level starts.
    fn there(&self, of: &[usize]) -> bool {
        self.members(of).iter().all(|n| !self.made.off.contains(n) && self.nodes[*n].fields.bool("enabled").unwrap_or(true))
    }

    fn who(&self, f: &Fields, key: &str) -> Who {
        match refs(f, key).first() {
            Some(&node) => Who::Npc { node, def: self.def_of(node) },
            None => Who::Player,
        }
    }

    /// The `NpcDefs` name of a character of the level, where it says.
    fn def_of(&self, node: usize) -> String {
        let f = self.nodes.get(node).map(|o| &o.fields);
        f.and_then(|f| ["npcDefName", "npcName", "defName", "name"].iter().find_map(|k| f.str(k)).filter(|s| !s.is_empty())).unwrap_or("").to_owned()
    }

    /// Where a node is, when it is a place: a marker, anything with a transform, or the first of a
    /// group of them.
    fn place(&self, node: usize) -> Option<Place> {
        let o = self.nodes.get(node)?;
        if o.class == "Clump" {
            return self.members(&[node]).into_iter().rev().find_map(|m| self.place(m));
        }
        let f = &o.fields;
        if let Some(p) = f.vec4("pos") {
            let yaw = f.vec4("quat").map(|q| yaw_of(Quat::from_xyzw(q.x, q.y, q.z, q.w).normalize() * Vec3::NEG_Z));
            return Some(Place { pos: p.truncate(), yaw });
        }
        let m = f.mat4("transform")?;
        Some(Place { pos: m.w_axis.truncate(), yaw: Some(yaw_of(-m.z_axis.truncate())) })
    }

    fn place_of(&self, f: &Fields, key: &str) -> Option<Place> {
        refs(f, key).first().and_then(|&n| self.place(n))
    }

    /// The transform a node stands for: a marker's place, turn and size, or a transform.
    fn matrix(&self, node: usize) -> Option<Mat4> {
        let f = &self.nodes.get(node)?.fields;
        if let Some(p) = f.vec4("pos") {
            let q = f.vec4("quat").map_or(Quat::IDENTITY, |q| Quat::from_xyzw(q.x, q.y, q.z, q.w).normalize());
            let s = f.vec4("scale").map_or(Vec3::ONE, |s| s.truncate());
            return Some(Mat4::from_scale_rotation_translation(s, q, p.truncate()));
        }
        f.mat4("transform")
    }

    fn rail(&self, node: usize) -> Vec<Vec3> {
        let Some(f) = self.nodes.get(node).map(|o| &o.fields) else { return Vec::new() };
        refs(f, "dataPoints").into_iter().filter_map(|p| self.place(p)).map(|p| p.pos).collect()
    }

    fn camera(&self, f: &Fields) -> Camera {
        // The key frames are in a group of their own, of one as a rule.
        let keys = self.members(&refs(f, "cameras")).into_iter().rev().filter_map(|k| self.nodes.get(k)).filter(|o| o.class == "CameraKeyFrame").filter_map(|o| key_frame(&o.fields)).collect();
        Camera {
            keys,
            secs: f.f32("duration").unwrap_or(0.0).max(0.0),
            blend_in: f.f32("fadeInDuration").unwrap_or(0.0).max(0.0),
            blend_out: f.f32("fadeOutDuration").unwrap_or(0.0).max(0.0),
            kill_prior: f.bool("killPriorCams").unwrap_or(true),
            look_at_player: f.bool("lookAtPlayer").unwrap_or(false),
            look_at: self.place_of(f, "lookAtMarker").map(|p| p.pos),
            rail: refs(f, "rail").first().map(|&r| self.rail(r)).unwrap_or_default(),
        }
    }

    /// The work of a step of these classes; `None` for one not understood.
    fn step(&self, class: &str, f: &Fields) -> Option<Vec<What>> {
        let text = |k: &str| f.str(k).map(str::trim).filter(|s| !s.is_empty()).map(str::to_owned);
        let secs = |k: &str| f.f32(k).unwrap_or(0.0).max(0.0);
        let speed = |k: &str| f.f32(k).filter(|s| *s > 0.01).unwrap_or(1.0);
        let one = |w: What| Some(vec![w]);
        match class {
            "AvatarPlayEmote" | "AvatarPlayEmoteLoop" => one(What::Emote {
                who: self.who(f, "npc"),
                name: text("name")?,
                level: f.u32("level").filter(|l| (1..=16).contains(l)).unwrap_or(1) as u8,
                speed: speed("speedMultiplier"),
                mirror: f.bool("mirror").unwrap_or(false),
                hold: secs("emoteLoopDuration"),
            }),
            "PlayAvatarAnimSeq" => {
                let who = if f.bool("useLocal").unwrap_or(true) { Who::Player } else { self.who(f, "npcToMimic") };
                one(What::Anim { who, clip: text("animName")?, speed: speed("speedMultiplier"), mirror: f.bool("mirror").unwrap_or(false) })
            }
            "Npc_PlayAnim" => one(match text("anim") {
                Some(clip) => What::Anim { who: self.who(f, "npc"), clip, speed: speed("speedMult"), mirror: f.bool("mirror").unwrap_or(false) },
                // No clip is back to the character's own idle.
                None => What::Stance { who: self.who(f, "npc"), stance: Stance::Stand },
            }),
            "AvatarSetStance" => {
                let stance = if f.bool("sleep") == Some(true) {
                    Stance::Sleep
                } else if f.bool("sit") == Some(true) {
                    Stance::Sit
                } else {
                    Stance::Stand
                };
                one(What::Stance { who: self.who(f, "npc"), stance })
            }
            "AvatarSetPos" => one(What::Move { who: Who::Player, to: self.place_of(f, "marker")?, secs: 0.0 }),
            "AvatarGrindToMarker" => one(What::Move { who: Who::Player, to: self.place_of(f, "marker")?, secs: GRIND }),
            "AvatarGrindToPos" => {
                let to = self.place_of(f, "target").or_else(|| refs(f, "grindAlongRail").first().and_then(|&r| self.rail(r).last().map(|p| Place { pos: *p, yaw: None })))?;
                let secs = if f.bool("useTime") == Some(true) { secs("time") } else { GRIND };
                one(What::Move { who: self.who(f, "npc"), to, secs })
            }
            "Npc_Teleport" => one(What::Move { who: self.who(f, "npc"), to: self.place_of(f, "position")?, secs: 0.0 }),
            "Npc_Appear" => one(What::Move { who: self.who(f, "npc"), to: self.place_of(f, "appearPos")?, secs: 0.0 }),
            "Npc_Turn" | "Npc_LookAtObject" => {
                let toward = self.place_of(f, if class == "Npc_Turn" { "direction" } else { "target" })?.pos;
                self.each_npc(f, |who| What::Turn { who, toward })
            }
            "Npc_GoToSkyAsStar" => self.each_npc(f, |who| What::Appear { who, on: false }),
            "Npc_ComeFromSkyAsStar" => self.each_npc(f, |who| What::Appear { who, on: true }),
            "TransformNpc" => one(What::Move { who: self.who(f, "npc"), to: self.place_of(f, "target")?, secs: secs("time") }),
            "Npc_WalkTo" => one(What::Move { who: self.who(f, "npc"), to: self.place_of(f, "target")?, secs: secs("duration").max(GRIND) }),
            "AvatarLookAt" => one(What::Turn { who: Who::Player, toward: self.place_of(f, "target")?.pos }),
            "TransformObject" => {
                let target = refs(f, "target").first().copied().or_else(|| refs(f, "targets").first().copied())?;
                let to = self.matrix(target)?;
                let secs = secs("time");
                let objects = self.objects(&refs(f, "objects"));
                // Characters carried are characters moved.
                let mut all: Vec<What> = self
                    .members(&refs(f, "objects"))
                    .into_iter()
                    .filter(|&n| self.nodes[n].class == "Npc")
                    .map(|node| What::Move { who: Who::Npc { node, def: self.def_of(node) }, to: self.place(target).unwrap_or(Place { pos: to.w_axis.truncate(), yaw: None }), secs })
                    .collect();
                if !objects.is_empty() {
                    let flag = |k: &str, or: bool| f.bool(k).unwrap_or(or);
                    let takes = [flag("transformPos", true), flag("transformRot", false), flag("transformScale", false)];
                    // `smooth` eases both ends.
                    let ease = [flag("easeIn", false) || flag("smooth", false), flag("easeOut", false) || flag("smooth", false)];
                    all.push(What::Carry { objects, to, secs, takes, ease });
                }
                (!all.is_empty()).then_some(all)
            }
            "MoveObjectAlongRail" => {
                let objects = self.objects(&refs(f, "objects"));
                let points = refs(f, "rail").first().map(|&r| self.rail(r)).unwrap_or_default();
                (!objects.is_empty() && points.len() > 1).then_some(())?;
                // At a speed in metres a second, or in a time.
                let length: f32 = points.windows(2).map(|w| w[0].distance(w[1])).sum();
                let speed = f.f32("speed").filter(|s| *s > 0.01 && f.bool("useSpeed") == Some(true));
                one(What::Rail { objects, points, secs: speed.map_or(secs("time"), |s| length / s) })
            }
            "PlaySound2D" | "PlaySound3D" => one(What::Sound { event: text("sound")?, music: false, volume: f.f32("volume").unwrap_or(1.0), fade: 0.0, cut: 0.0 }),
            "SoundEmitter" => one(What::Sound { event: text("soundName")?, music: false, volume: f.f32("volume").unwrap_or(1.0), fade: 0.0, cut: 0.0 }),
            "PlayMusic" => {
                let event = text("music").filter(|m| m != "null").unwrap_or_default();
                one(What::Sound { event, music: true, volume: f.f32("volume").unwrap_or(1.0), fade: secs("fadeTime"), cut: secs("prevFadeOutTime") })
            }
            "DisplayText" | "DialogHintTimed" | "Npc_Chat" | "DisplayTextStandard" | "AvatarSpeak" | "DisplayTitleCard" => {
                let who = |k: &str| refs(f, k).first().map(|_| self.who(f, k));
                let place = |k: &str| self.place_of(f, k).map(|p| p.pos);
                one(What::Text(super::words::read(class, f, who, place)?))
            }
            "Npc_SetDef" => {
                let def = text("defName")?;
                let mut all: Vec<What> = self.each_npc(f, |who| What::Dress { who, def: def.clone() }).unwrap_or_default();
                if let Some(&node) = refs(f, "npc").first().filter(|&&n| self.nodes.get(n).is_some_and(|o| o.class == "Npc")) {
                    all.push(What::Dress { who: Who::Npc { node, def: self.def_of(node) }, def: def.clone() });
                }
                (!all.is_empty()).then_some(all)
            }
            "Npc_Hide" => self.each_npc(f, |who| What::Appear { who, on: false }),
            _ => None,
        }
    }
}

/// Seconds a walk or glide to a place is taken to last when the step gives a speed instead.
const GRIND: f32 = 1.5;

/// Turn about the vertical of a direction, 0 along -Z, as kids are turned in the app.
fn yaw_of(d: Vec3) -> f32 {
    (-d.x).atan2(-d.z)
}

fn key_frame(f: &Fields) -> Option<CameraSpot> {
    let raw = f.raw("transform")?;
    let m: [f32; 16] = std::array::from_fn(|i| raw.get(i * 4..i * 4 + 4).map_or(f32::NAN, |b| f32::from_le_bytes(b.try_into().unwrap_or_default())));
    if m.iter().any(|v| !v.is_finite()) {
        return None;
    }
    let drift = f.vec4("panDirection").map_or(Vec3::ZERO, |v| v.truncate()) * f.f32("panSpeed").unwrap_or(0.0);
    let focus = Focus {
        distance: f.f32("depthOfFieldFocusPlane").unwrap_or(0.0),
        zone: f.f32("depthOfFieldFocusZone").unwrap_or(0.0),
        near_blur: f.f32("depthOfFieldNearBlur").unwrap_or(0.0),
        far_blur: f.f32("depthOfFieldFarBlur").unwrap_or(0.0),
    };
    camera_spots::from_parts(&m, f.u32("lensPreset").unwrap_or(0), f.f32("fov").unwrap_or(0.0), drift, focus)
}
