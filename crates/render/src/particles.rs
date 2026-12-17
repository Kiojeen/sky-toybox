use bytemuck::{Pod, Zeroable};
use glam::{Mat4, Vec3};

use data::kid::anim::AnimEntryMeta;
use data::kid::pose::CapeLevel;
use data::kid::catalog::{OutfitItem, OutfitSlot};
use data::game::mesh::{Bone, GameMesh};

pub const PARTICLE_WGSL: &str = include_str!("particles.wgsl");

#[repr(C)]
#[derive(Clone, Copy, Pod, Zeroable)]
pub struct ParticleVertexGpu {
    pub pos: [f32; 3],
    pub uv: [f32; 2],
    pub color: [f32; 4],
}

/// UV regions `[u0, v0, u1, v1]` inside `ParticleAtlas.ktx` from Sky's `Persistent.lua`.
#[allow(dead_code)]
mod atlas {
    pub const GLOW: [f32; 4] = [0.625, 0.125, 0.75, 0.25];
    pub const GLITTER: [f32; 4] = [0.75, 0.0, 1.0, 0.25];
    pub const STAR: [f32; 4] = [0.25, 0.375, 0.375, 0.5];
    pub const DOT: [f32; 4] = [0.375, 0.375, 0.5, 0.5];
    pub const RING: [f32; 4] = [0.75, 0.25, 1.0, 0.5];
    pub const PETAL: [f32; 4] = [0.375, 0.125, 0.5, 0.25];
    pub const WISPY: [f32; 4] = [0.375, 0.25, 0.5, 0.375];
    pub const BOON: [f32; 4] = [0.25, 0.5, 0.5, 0.75];
    pub const EXCLAMATION: [f32; 4] = [0.0, 0.75, 0.0625, 0.8125];
    pub const HEART: [f32; 4] = [0.0, 0.8125, 0.0625, 0.875];
    pub const SLEEP: [f32; 4] = [0.0625, 0.8125, 0.125, 0.875];
    pub const LIGHTBULB: [f32; 4] = [0.125, 0.75, 0.25, 0.875];
    pub const HAHAHA: [f32; 4] = [0.0, 0.875, 0.0625, 0.9375];
    pub const ANGRYVEIN: [f32; 4] = [0.0625, 0.875, 0.125, 0.9375];
    pub const BUBBLE: [f32; 4] = [0.125, 0.875, 0.1875, 0.9375];
    pub const FEATHER: [f32; 4] = [0.1875, 0.9375, 0.25, 1.0];
}

#[derive(Clone, Debug)]
pub enum OutfitFxKind {
    /// The emblems down the back of a cape that has levels: each place is where the emblem sits
    /// on the cape in the bind pose, and `shapes` are its parts, from the inner emblem out to
    /// the frames that come with higher levels.
    CapeStars {
        places: Vec<Mat4>,
        shapes: Vec<StarShape>,
    },
    HeadOrb {
        color: [f32; 3],
    },
    WingSparks {
        color: [f32; 3],
        uv: [f32; 4],
    },
    ItemGlow {
        bone_name: &'static str,
        offset: Vec3,
        color: [f32; 3],
        intensity: f32,
        is_fire: bool,
    },
}

/// How far a cape's emblem floats off the cloth so that it is not inside it, model units.
const STAR_LIFT: f32 = 0.35;
/// How big an emblem is on the cape: the game's pieces are about a unit across, a cape about seven.
const STAR_SIZE: f32 = 0.5;
/// Down the middle of the back, in model units from the chest: the emblems are one apart.
const STAR_ROW: [f32; 5] = [1.55, 0.55, -0.45, -1.45, -2.45];

/// Inside the filled square of the particle atlas, where every point is opaque.
const SOLID: [f32; 2] = [0.0625, 0.1875];

/// One part of a cape emblem: a flat picture in the plane of the cloth, one unit or so across.
#[derive(Clone, Debug)]
pub struct StarShape {
    pub points: Vec<[f32; 2]>,
    pub indices: Vec<u32>,
}

impl StarShape {
    pub fn of(mesh: &GameMesh) -> Self {
        Self { points: mesh.positions.iter().map(|p| [p.x, p.y]).collect(), indices: mesh.indices.clone() }
    }
}

/// Extract cape wing-star placements, `outfit_event` emitters, and glowing light attachments.
pub fn extract_outfit_fx(
    slot: OutfitSlot,
    item: &OutfitItem,
    mesh: &GameMesh,
    is_rigged: bool,
    stars: &[StarShape],
) -> Vec<OutfitFxKind> {
    let mut out = Vec::new();
    let nl = item.raw.name.to_ascii_lowercase();

    if slot == OutfitSlot::Wing && !stars.is_empty() && item.raw.wing_star.as_deref().is_some_and(|n| !n.is_empty() && n != "None") {
        let scale = item.raw.wing_star_scale.unwrap_or(1.0).clamp(0.4, 2.0) * STAR_SIZE;
        let chest = find_bone_bind_pos(&mesh.bones, "M_chest").unwrap_or(Vec3::new(0.0, 9.58, -0.68));
        // Where the cloth is at the back, found from the cape itself: the cape is thicker than the
        // body under it, and an emblem inside it would be hidden from every side.
        let back = |y: f32| {
            mesh.positions
                .iter()
                .filter(|p| p.x.abs() < 0.7 && (p.y - y).abs() < 0.5)
                .map(|p| p.z)
                .fold(None, |m: Option<f32>, z| Some(m.map_or(z, |m| m.max(z))))
        };
        let places = STAR_ROW
            .iter()
            .filter_map(|dy| {
                let y = chest.y + dy;
                let z = back(y)?;
                // The cloth slopes outwards towards the hem; lie along it.
                let slope = (back(y + 0.5).unwrap_or(z) - back(y - 0.5).unwrap_or(z)) / 1.0;
                let up = Vec3::new(0.0, 1.0, slope).normalize();
                let out = Vec3::new(0.0, -slope, 1.0).normalize();
                Some(Mat4::from_cols(
                    (Vec3::X * scale).extend(0.0),
                    (up * scale).extend(0.0),
                    out.extend(0.0),
                    Vec3::new(chest.x, y, z + STAR_LIFT).extend(1.0),
                ))
            })
            .collect::<Vec<_>>();
        if !places.is_empty() {
            out.push(OutfitFxKind::CapeStars { places, shapes: stars.to_vec() });
        }
    }

    if let Some(ev) = &item.raw.outfit_event {
        match ev.as_str() {
            "SocialAntlerHelmOrbEvent" => {
                out.push(OutfitFxKind::HeadOrb {
                    color: [1.0, 0.86, 0.48],
                });
            }
            "FlowerHornEffects" | "FlowerFootstepEffects" | "AlmondBlossomWingEffects" => {
                out.push(OutfitFxKind::WingSparks {
                    color: [1.0, 0.76, 0.86],
                    uv: atlas::PETAL,
                });
            }
            "BluebirdWingEffects" => {
                out.push(OutfitFxKind::WingSparks {
                    color: [0.48, 0.82, 1.0],
                    uv: atlas::FEATHER,
                });
            }
            "BlueTearWingEffects" => {
                out.push(OutfitFxKind::WingSparks {
                    color: [0.36, 0.86, 1.0],
                    uv: atlas::GLOW,
                });
            }
            "MaypoleWingEffects" | "Anni2026WingEffects" => {
                out.push(OutfitFxKind::WingSparks {
                    color: [1.0, 0.86, 0.44],
                    uv: atlas::STAR,
                });
            }
            _ => {}
        }
    }

    // Props / headwear with built-in flames, lanterns, candles, or glowing crystals
    let is_fire = nl.contains("fire") || nl.contains("candle") || nl.contains("torch") || nl.contains("brazier");
    let is_lamp = nl.contains("lantern") || nl.contains("projector") || nl.contains("starjar") || nl.contains("lamp");
    if is_fire || is_lamp {
        let (bone_name, offset) = match slot {
            OutfitSlot::Hair | OutfitSlot::Hat | OutfitSlot::Mask | OutfitSlot::Face | OutfitSlot::Horn => {
                ("M_head", Vec3::new(0.0, 0.9, -0.35))
            }
            OutfitSlot::Prop if !is_rigged => ("M_chest", Vec3::new(0.0, 0.25, 1.45)),
            _ => ("M_chest", Vec3::new(0.0, 0.4, -0.45)),
        };
        let color = if is_fire {
            [1.0, 0.58, 0.22]
        } else {
            [1.0, 0.88, 0.56]
        };
        out.push(OutfitFxKind::ItemGlow {
            bone_name,
            offset,
            color,
            intensity: if is_fire { 1.4 } else { 1.15 },
            is_fire,
        });
    }

    out
}

#[derive(Clone, Copy)]
struct EffectSpec {
    uv: [f32; 4],
    additive: bool,
    color: [f32; 3],
    size: f32,
    life: f32,
    rate: f32,
    spread: f32,
    vel_y: f32,
    gravity: f32,
    light_intensity: f32,
}

fn classify_effect(name: &str) -> EffectSpec {
    let mut spec = classify_shape(name);
    if let Some(c) = colour_word(&name.to_ascii_lowercase()) {
        spec.color = c;
    }
    spec
}

/// The colour an effect's name asks for (`EmoteBlueTrailSmallFollow`, `EmoteOrbRed`).
fn colour_word(n: &str) -> Option<[f32; 3]> {
    const WORDS: [(&str, [f32; 3]); 7] = [
        ("blue", [0.50, 0.72, 1.0]),
        ("cyan", [0.45, 0.95, 1.0]),
        ("red", [1.0, 0.38, 0.34]),
        ("green", [0.50, 1.0, 0.58]),
        ("yellow", [1.0, 0.90, 0.40]),
        ("orange", [1.0, 0.62, 0.28]),
        ("pink", [1.0, 0.55, 0.78]),
    ];
    WORDS.iter().find(|(w, _)| n.contains(w)).map(|&(_, c)| c)
}

fn classify_shape(name: &str) -> EffectSpec {
    let n = name.to_ascii_lowercase();
    if n.contains("blowkiss") || n.contains("heart") {
        EffectSpec {
            uv: atlas::HEART,
            additive: false,
            color: [1.0, 0.45, 0.68],
            size: 0.44,
            life: 1.35,
            rate: 5.5,
            spread: 0.45,
            vel_y: 1.35,
            gravity: 0.1,
            light_intensity: 0.55,
        }
    } else if n.contains("zzz") || n.contains("sleep") {
        EffectSpec {
            uv: atlas::SLEEP,
            additive: false,
            color: [0.85, 0.88, 1.0],
            size: 0.48,
            life: 1.6,
            rate: 2.8,
            spread: 0.25,
            vel_y: 1.1,
            gravity: 0.0,
            light_intensity: 0.0,
        }
    } else if n.contains("lightbulb") || n.contains("think") {
        EffectSpec {
            uv: atlas::LIGHTBULB,
            additive: true,
            color: [1.0, 0.92, 0.42],
            size: 0.72,
            life: 0.95,
            rate: 3.5,
            spread: 0.12,
            vel_y: 0.55,
            gravity: 0.0,
            light_intensity: 1.35,
        }
    } else if n.contains("haha") || n.contains("laugh") {
        EffectSpec {
            uv: atlas::HAHAHA,
            additive: false,
            color: [1.0, 0.92, 0.50],
            size: 0.52,
            life: 1.1,
            rate: 4.5,
            spread: 0.55,
            vel_y: 1.4,
            gravity: -0.2,
            light_intensity: 0.3,
        }
    } else if n.contains("angry") || n.contains("vein") {
        EffectSpec {
            uv: atlas::ANGRYVEIN,
            additive: false,
            color: [1.0, 0.28, 0.24],
            size: 0.55,
            life: 0.85,
            rate: 4.0,
            spread: 0.28,
            vel_y: 0.4,
            gravity: 0.0,
            light_intensity: 0.0,
        }
    } else if n.contains("alert") || n.contains("shocked") {
        EffectSpec {
            uv: atlas::EXCLAMATION,
            additive: false,
            color: [1.0, 0.48, 0.26],
            size: 0.62,
            life: 0.9,
            rate: 3.5,
            spread: 0.20,
            vel_y: 0.9,
            gravity: 0.0,
            light_intensity: 0.4,
        }
    } else if n.contains("bubble") {
        EffectSpec {
            uv: atlas::BUBBLE,
            additive: false,
            color: [0.76, 0.94, 1.0],
            size: 0.42,
            life: 1.7,
            rate: 9.0,
            spread: 0.85,
            vel_y: 1.4,
            gravity: -0.25,
            light_intensity: 0.35,
        }
    } else if n.contains("tear") {
        EffectSpec {
            uv: atlas::DOT,
            additive: false,
            color: [0.55, 0.85, 1.0],
            size: 0.22,
            life: 0.9,
            rate: 12.0,
            spread: 0.42,
            vel_y: -0.4,
            gravity: 3.8,
            light_intensity: 0.0,
        }
    } else if n.contains("butterfly") {
        EffectSpec {
            uv: atlas::BOON,
            additive: true,
            color: [1.0, 0.86, 0.44],
            size: 0.58,
            life: 1.35,
            rate: 5.0,
            spread: 0.45,
            vel_y: 0.9,
            gravity: -0.1,
            light_intensity: 1.25,
        }
    } else if n.contains("sparkler") || n.contains("firework") || n.contains("celebrate") || n.contains("juggle") || n.contains("dazzle") {
        EffectSpec {
            uv: atlas::GLITTER,
            additive: true,
            color: [1.0, 0.82, 0.42],
            size: 0.50,
            life: 0.85,
            rate: 26.0,
            spread: 1.6,
            vel_y: 1.5,
            gravity: 1.8,
            light_intensity: 1.55,
        }
    } else if n.contains("orb") || n.contains("ball") || n.contains("halo") || n.contains("lamp") || n.contains("glowsphere") {
        // Soft balls of light that follow a hand or float about the head.
        EffectSpec {
            uv: atlas::GLOW,
            additive: true,
            color: [1.0, 0.92, 0.62],
            size: 0.70,
            life: 0.9,
            rate: 7.0,
            spread: 0.30,
            vel_y: 0.35,
            gravity: 0.0,
            light_intensity: 1.45,
        }
    } else if n.contains("ring") || n.contains("showoff") || n.contains("explode") || n.contains("burst") {
        EffectSpec {
            uv: atlas::RING,
            additive: true,
            color: [1.0, 0.92, 0.65],
            size: 0.85,
            life: 0.7,
            rate: 9.0,
            spread: 0.9,
            vel_y: 0.5,
            gravity: 0.0,
            light_intensity: 1.2,
        }
    } else if n.contains("trail") || n.contains("magnetize") || n.contains("spark") || n.contains("megamote") || n.contains("motespawn") {
        EffectSpec {
            uv: atlas::GLITTER,
            additive: true,
            color: [1.0, 0.90, 0.58],
            size: 0.36,
            life: 0.8,
            rate: 16.0,
            spread: 0.55,
            vel_y: 0.5,
            gravity: 0.2,
            light_intensity: 1.0,
        }
    } else if n.contains("chest") {
        EffectSpec {
            uv: atlas::GLOW,
            additive: true,
            color: [1.0, 0.88, 0.60],
            size: 0.75,
            life: 1.1,
            rate: 5.0,
            spread: 0.22,
            vel_y: 0.35,
            gravity: 0.0,
            light_intensity: 1.35,
        }
    } else if n.contains("cold") || n.contains("breath") || n.contains("cloud") || n.contains("dust") || n.contains("smoke") || n.contains("foot") {
        EffectSpec {
            uv: atlas::WISPY,
            additive: false,
            color: [0.88, 0.94, 1.0],
            size: 0.60,
            life: 1.0,
            rate: 8.0,
            spread: 0.55,
            vel_y: 0.55,
            gravity: -0.15,
            light_intensity: 0.0,
        }
    } else if n.contains("pray") || n.contains("apologize") || n.contains("glow") || n.contains("clap") {
        EffectSpec {
            uv: atlas::GLOW,
            additive: true,
            color: [1.0, 0.90, 0.58],
            size: 0.64,
            life: 0.95,
            rate: 12.0,
            spread: 0.48,
            vel_y: 0.85,
            gravity: 0.0,
            light_intensity: 1.30,
        }
    } else {
        // Trails / chest sparkles / general emote shimmer
        EffectSpec {
            uv: atlas::STAR,
            additive: true,
            color: [0.95, 0.90, 0.65],
            size: 0.40,
            life: 0.78,
            rate: 14.0,
            spread: 0.85,
            vel_y: 0.95,
            gravity: 0.4,
            light_intensity: 0.85,
        }
    }
}

#[derive(Clone, Copy)]
struct SimParticle {
    pos: Vec3,
    vel: Vec3,
    gravity: f32,
    age: f32,
    life: f32,
    size: f32,
    color: [f32; 3],
    uv: [f32; 4],
    additive: bool,
}

pub struct ParticleSim {
    particles: Vec<SimParticle>,
    last_time_sec: f32,
    spawn_accum: f32,
    rng: u64,
}

impl ParticleSim {
    pub fn new() -> Self {
        Self {
            particles: Vec::with_capacity(256),
            last_time_sec: 0.0,
            spawn_accum: 0.0,
            rng: 0x9e37_79b9_7f4a_7c15,
        }
    }

    fn rand01(&mut self) -> f32 {
        let mut x = self.rng;
        x ^= x << 13;
        x ^= x >> 7;
        x ^= x << 17;
        self.rng = x;
        ((x >> 40) as f32) / ((1u64 << 24) as f32)
    }

    fn rand_vec3(&mut self) -> Vec3 {
        Vec3::new(
            self.rand01() * 2.0 - 1.0,
            self.rand01() * 2.0 - 1.0,
            self.rand01() * 2.0 - 1.0,
        )
    }

    #[allow(clippy::too_many_arguments)]
    pub fn step_and_build(
        &mut self,
        time_sec: f32,
        cam_right: Vec3,
        cam_up: Vec3,
        ref_bones: Option<&[Bone]>,
        ref_posed_world: &[Mat4],
        anim_entry: Option<&AnimEntryMeta>,
        clip_local_frame: f32,
        outfit_fx: &[OutfitFxKind],
        cape: CapeLevel,
    ) -> (
        Vec<ParticleVertexGpu>,
        Vec<u32>,
        Vec<ParticleVertexGpu>,
        Vec<u32>,
        [f32; 4],
        [f32; 4],
    ) {
        let dt = if self.last_time_sec <= 0.0 {
            0.016
        } else {
            (time_sec - self.last_time_sec).clamp(0.0, 0.08)
        };
        self.last_time_sec = time_sec;

        // Age & cull existing particles
        for p in &mut self.particles {
            p.age += dt;
            p.vel.y -= p.gravity * dt;
            p.pos += p.vel * dt;
        }
        self.particles.retain(|p| p.age < p.life);

        let mut best_light_pos = [0.0f32; 4];
        let mut best_light_col = [0.0f32; 4];

        let mut alpha_v = Vec::new();
        let mut alpha_i = Vec::new();
        let mut add_v = Vec::new();
        let mut add_i = Vec::new();

        // 1. Spawn particles and collect dynamic point lights from animation events
        if let Some(entry) = anim_entry {
            let cur_frame = clip_local_frame.round() as u32;
            for ev in &entry.particle_events {
                let single_trigger = ev.end_frame <= ev.start_frame + 1;
                let active = single_trigger
                    || (cur_frame >= ev.start_frame && cur_frame <= ev.end_frame);
                if !active {
                    continue;
                }
                let origin = resolve_bone_world_pos(ref_bones, ref_posed_world, &ev.bone_name, ev.offset);
                let spec = classify_effect(&ev.effect_name);

                if spec.light_intensity > best_light_col[3] {
                    best_light_pos = [origin.x, origin.y, origin.z, 9.5];
                    best_light_col = [spec.color[0], spec.color[1], spec.color[2], spec.light_intensity];
                }

                // Emit particles cleanly within pool budget
                self.spawn_accum += spec.rate * dt;
                let max_spawn = ((spec.rate * dt).ceil() as usize).clamp(1, 3);
                let mut spawned = 0usize;
                while self.spawn_accum >= 1.0 && spawned < max_spawn && self.particles.len() < 360 {
                    self.spawn_accum -= 1.0;
                    spawned += 1;
                    let jitter = self.rand_vec3();
                    let vel = Vec3::new(
                        jitter.x * spec.spread,
                        spec.vel_y + jitter.y.abs() * (spec.spread * 0.6),
                        jitter.z * spec.spread,
                    );
                    let life_jitter = 0.8 + 0.4 * self.rand01();
                    let size_jitter = 0.8 + 0.4 * self.rand01();
                    self.particles.push(SimParticle {
                        pos: origin + jitter * 0.14,
                        vel,
                        gravity: spec.gravity,
                        age: 0.0,
                        life: spec.life * life_jitter,
                        size: spec.size * size_jitter,
                        color: spec.color,
                        uv: spec.uv,
                        additive: spec.additive,
                    });
                }
            }
        }

        // 2. Render outfit FX (cape wing stars, glowing antler orbs, petals/fire sparks)
        for fx in outfit_fx {
            match fx {
                OutfitFxKind::CapeStars { places, shapes } => {
                    // From where an emblem is in the bind pose to where the chest has taken it.
                    let chest = resolve_bone_skin_mat(ref_bones, ref_posed_world, "M_chest").unwrap_or(Mat4::IDENTITY);
                    // White, as on the game's capes, whatever light the star has when it is used.
                    let ink = [1.0, 1.0, 1.0, 0.95];
                    for place in places.iter().take(cape.diamonds as usize) {
                        let on = chest * *place;
                        // The inner emblem first, then the frames a higher level brings.
                        for shape in shapes.iter().take(1 + cape.frames as usize) {
                            let base = add_v.len() as u32;
                            add_v.extend(shape.points.iter().map(|p| ParticleVertexGpu {
                                pos: on.transform_point3(Vec3::new(p[0], p[1], 0.0)).to_array(),
                                uv: SOLID,
                                color: ink,
                            }));
                            add_i.extend(shape.indices.iter().map(|i| base + i));
                        }
                    }
                }
                OutfitFxKind::HeadOrb { color } => {
                    let head_p = resolve_bone_world_pos(
                        ref_bones,
                        ref_posed_world,
                        "M_head",
                        Vec3::new(0.0, 2.3, -0.15),
                    );
                    let bob = Vec3::new(
                        (time_sec * 1.7).cos() * 0.14,
                        (time_sec * 2.3).sin() * 0.18,
                        (time_sec * 1.3).sin() * 0.10,
                    );
                    let wp = head_p + bob;
                    if 1.15 > best_light_col[3] {
                        best_light_pos = [wp.x, wp.y, wp.z, 8.5];
                        best_light_col = [color[0], color[1], color[2], 1.15];
                    }
                    push_quad(
                        &mut add_v,
                        &mut add_i,
                        wp,
                        cam_right,
                        cam_up,
                        0.42,
                        atlas::DOT,
                        [color[0], color[1], color[2], 1.0],
                    );
                    push_quad(
                        &mut add_v,
                        &mut add_i,
                        wp,
                        cam_right,
                        cam_up,
                        1.05,
                        atlas::GLOW,
                        [color[0], color[1], color[2], 0.65],
                    );
                }
                OutfitFxKind::WingSparks { color, uv } => {
                    if self.particles.len() < 360 && self.rand01() < dt * 7.0 {
                        let cape_p = resolve_bone_world_pos(
                            ref_bones,
                            ref_posed_world,
                            "M_capBRoot",
                            Vec3::new(0.0, -1.2, 0.9),
                        );
                        let j = self.rand_vec3();
                        self.particles.push(SimParticle {
                            pos: cape_p + j * Vec3::new(1.5, 1.3, 0.7),
                            vel: Vec3::new(j.x * 0.35, -0.35 + j.y * 0.2, j.z * 0.35),
                            gravity: 0.15,
                            age: 0.0,
                            life: 1.5,
                            size: 0.30,
                            color: *color,
                            uv: *uv,
                            additive: *uv == atlas::GLOW || *uv == atlas::STAR,
                        });
                    }
                }
                OutfitFxKind::ItemGlow {
                    bone_name,
                    offset,
                    color,
                    intensity,
                    is_fire,
                } => {
                    let wp = resolve_bone_world_pos(ref_bones, ref_posed_world, bone_name, *offset);
                    if *intensity > best_light_col[3] {
                        best_light_pos = [wp.x, wp.y, wp.z, 9.0];
                        best_light_col = [color[0], color[1], color[2], *intensity];
                    }
                    let flicker = 0.88 + 0.12 * (time_sec * 9.0).sin();
                    push_quad(
                        &mut add_v,
                        &mut add_i,
                        wp,
                        cam_right,
                        cam_up,
                        0.85 * flicker,
                        atlas::GLOW,
                        [color[0], color[1], color[2], 0.55],
                    );
                    if *is_fire && self.particles.len() < 360 && self.rand01() < dt * 10.0 {
                        let j = self.rand_vec3();
                        let vy = 1.15 + self.rand01() * 0.5;
                        self.particles.push(SimParticle {
                            pos: wp + j * 0.18,
                            vel: Vec3::new(j.x * 0.28, vy, j.z * 0.28),
                            gravity: -0.2,
                            age: 0.0,
                            life: 0.85,
                            size: 0.24,
                            color: *color,
                            uv: atlas::GLITTER,
                            additive: true,
                        });
                    }
                }
            }
        }

        // 3. Emit billboard quads for all active simulated particles
        for p in &self.particles {
            let t = (p.age / p.life.max(0.01)).clamp(0.0, 1.0);
            let fade = if t < 0.15 {
                t / 0.15
            } else {
                (1.0 - (t - 0.15) / 0.85).powf(1.2)
            };
            let s = p.size * (0.7 + 0.45 * (1.0 - t));
            let col = [p.color[0], p.color[1], p.color[2], fade];
            if p.additive {
                push_quad(&mut add_v, &mut add_i, p.pos, cam_right, cam_up, s, p.uv, col);
            } else {
                push_quad(&mut alpha_v, &mut alpha_i, p.pos, cam_right, cam_up, s, p.uv, col);
            }
        }

        (alpha_v, alpha_i, add_v, add_i, best_light_pos, best_light_col)
    }
}

fn push_quad(
    verts: &mut Vec<ParticleVertexGpu>,
    indices: &mut Vec<u32>,
    center: Vec3,
    right: Vec3,
    up: Vec3,
    half_size: f32,
    uv: [f32; 4],
    color: [f32; 4],
) {
    let base = verts.len() as u32;
    let r = right * half_size;
    let u = up * half_size;
    verts.extend_from_slice(&[
        ParticleVertexGpu {
            pos: (center - r + u).to_array(),
            uv: [uv[0], uv[1]],
            color,
        },
        ParticleVertexGpu {
            pos: (center + r + u).to_array(),
            uv: [uv[2], uv[1]],
            color,
        },
        ParticleVertexGpu {
            pos: (center + r - u).to_array(),
            uv: [uv[2], uv[3]],
            color,
        },
        ParticleVertexGpu {
            pos: (center - r - u).to_array(),
            uv: [uv[0], uv[3]],
            color,
        },
    ]);
    indices.extend_from_slice(&[base, base + 1, base + 2, base, base + 2, base + 3]);
}

fn find_bone_bind_pos(bones: &[Bone], name: &str) -> Option<Vec3> {
    bones
        .iter()
        .find(|b| b.name == name)
        .map(|b| b.inv_bind.inverse().w_axis.truncate())
}

fn resolve_bone_world_mat(
    bones: Option<&[Bone]>,
    posed_world: &[Mat4],
    bone_name: &str,
) -> Option<Mat4> {
    let bones = bones?;
    let idx = bones
        .iter()
        .position(|b| b.name == bone_name)
        .or_else(|| {
            let trimmed = bone_name.trim_end_matches("AUX");
            bones.iter().position(|b| b.name == trimmed)
        })?;
    posed_world.get(idx).copied()
}

/// What a bone does to a point of the bind pose: its posed matrix after the inverse of its own.
fn resolve_bone_skin_mat(bones: Option<&[Bone]>, posed_world: &[Mat4], bone_name: &str) -> Option<Mat4> {
    let bones = bones?;
    let idx = bones.iter().position(|b| b.name == bone_name)?;
    Some(*posed_world.get(idx)? * bones[idx].inv_bind)
}

fn resolve_bone_world_pos(
    bones: Option<&[Bone]>,
    posed_world: &[Mat4],
    bone_name: &str,
    local_offset: Vec3,
) -> Vec3 {
    if let Some(m) = resolve_bone_world_mat(bones, posed_world, bone_name) {
        return m.transform_point3(local_offset);
    }
    Vec3::new(0.0, 10.5, -0.5) + local_offset
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn effect_names_pick_their_colour_and_light() {
        let blue = classify_effect("EmoteBlueTrailSmallFollow");
        let red = classify_effect("EmoteRedBallSmallFollow");
        assert!(blue.color[2] > blue.color[0], "blue trail is blue");
        assert!(red.color[0] > red.color[2], "red ball is red");
        assert!(red.light_intensity > 1.0, "a ball of light lights the kid");
        assert!(classify_effect("EmoteTearsTwo").color[2] > 0.9);
        assert!(classify_effect("EmoteChestIdle").light_intensity > 1.0);
    }
}
