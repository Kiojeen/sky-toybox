//! What the things are that the game has loaded beside the level, as far as their shaders and
//! textures tell.

use data::game::level::ShaderFamily;
use glam::Vec3;

use super::{Guest, Moment, Picture};

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub enum Sort {
    /// The player's own kid.
    You,
    Person,
    Spirit,
    Creature,
    /// Light, flames, trails, sparks.
    Effect,
    Thing,
}

impl Sort {
    pub const ALL: [Self; 6] = [Self::You, Self::Person, Self::Spirit, Self::Creature, Self::Effect, Self::Thing];
}

/// One of them, put together from all the draws it takes.
#[derive(Clone, Debug)]
pub struct Found {
    pub sort: Sort,
    /// The game's name for its main texture, or else for its shader.
    pub name: String,
    pub min: Vec3,
    pub max: Vec3,
    /// Indices into [`Moment::guests`].
    pub parts: Vec<usize>,
    /// The game drew it in the last frame.
    pub drawn: bool,
}

impl Found {
    pub fn middle(&self) -> Vec3 {
        (self.min + self.max) * 0.5
    }
}

/// What a guest is by itself. Nobody is [`Sort::You`] here: that takes the player's place.
pub fn sort(g: &Guest) -> Sort {
    let name = &*g.shader;
    let has = |words: &[&str]| words.iter().any(|w| name.contains(w));
    if has(&["Aura", "Ember", "Flame", "Sprite", "Trail", "Shout", "LensFlare", "Bub", "RainDrop", "Constellation"]) {
        Sort::Effect
    } else if name.starts_with("Avatar") || name.starts_with("InstancedSkyKid") {
        Sort::Person
    } else if name.starts_with("Spirit") {
        Sort::Spirit
    } else if has(&["Creature", "Bird", "Butterfl", "Manta", "Fish", "Crab", "Eel", "Squid", "Dragon", "DeerShout"]) {
        Sort::Creature
    } else if matches!(g.family, ShaderFamily::Glow | ShaderFamily::Translucent) {
        Sort::Effect
    } else {
        Sort::Thing
    }
}

/// How far the middles of one person's parts are apart at most: across, and up.
const REACH: [f32; 2] = [0.6, 1.4];
/// How far from the player's place their own kid may be.
const OWN: f32 = 1.6;

/// Everything in a moment beside the level, people as one each.
pub fn found(m: &Moment) -> Vec<Found> {
    let mut out: Vec<Found> = Vec::new();
    // The largest part of a person comes first, so the others gather around it.
    let mut order: Vec<usize> = (0..m.guests.len()).collect();
    order.sort_by_key(|i| std::cmp::Reverse(m.guests[*i].shape.mesh.positions.len()));
    for i in order {
        let g = &m.guests[i];
        let (sort, mesh) = (sort(g), &g.shape.mesh);
        let middle = (mesh.bbox_min + mesh.bbox_max) * 0.5;
        // A crowd drawn at once, as spirits of a memory are, stays one.
        let single = matches!(sort, Sort::Person | Sort::Spirit) && g.shape.copies.len() < 2;
        let near = |f: &&mut Found| {
            let first = &m.guests[f.parts[0]].shape.mesh;
            let d = (first.bbox_min + first.bbox_max) * 0.5 - middle;
            f.sort == sort && m.guests[f.parts[0]].shape.copies.len() < 2 && d.x.hypot(d.z) < REACH[0] && d.y.abs() < REACH[1]
        };
        if let Some(f) = out.iter_mut().find(near).filter(|_| single) {
            f.parts.push(i);
            f.min = f.min.min(mesh.bbox_min);
            f.max = f.max.max(mesh.bbox_max);
            f.drawn |= g.drawn;
            continue;
        }
        let name = match &g.pictures[0] {
            Picture::File(n) => n.to_string(),
            _ => g.shader.to_string(),
        };
        out.push(Found { sort, name, min: mesh.bbox_min, max: mesh.bbox_max, parts: vec![i], drawn: g.drawn });
    }
    if let Some(player) = m.view.as_ref().and_then(|v| v.player) {
        let far = |f: &Found| player.distance(player.clamp(f.min, f.max));
        let own = out.iter_mut().filter(|f| f.sort == Sort::Person && f.middle().distance(player) < 2.0 * OWN && far(f) < OWN);
        if let Some(f) = own.min_by(|a, b| a.middle().distance(player).total_cmp(&b.middle().distance(player))) {
            f.sort = Sort::You;
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::world::{Camera, Frame, Shape};
    use data::game::mesh::Mesh;
    use glam::Mat4;
    use std::sync::Arc;

    fn guest(shader: &str, family: ShaderFamily, middle: Vec3, half: f32, vertices: usize) -> Guest {
        let mesh = Mesh { bbox_min: middle - half, bbox_max: middle + half, positions: vec![middle; vertices], ..Mesh::default() };
        Guest {
            key: 0,
            shape: Arc::new(Shape { mesh, light: Vec::new(), copies: Vec::new() }),
            shader: shader.into(),
            family,
            params: Default::default(),
            pictures: [Picture::File(format!("{shader}Tex").into()), Picture::None, Picture::None, Picture::None],
            still: false,
            drawn: true,
        }
    }

    #[test]
    fn people_are_one_each_and_the_player_is_known() {
        use ShaderFamily as F;
        let (me, other) = (Vec3::new(10.0, 2.0, 0.0), Vec3::new(13.0, 2.0, 0.0));
        let camera = Camera { view: Mat4::IDENTITY, proj: Mat4::IDENTITY, view_proj: Mat4::IDENTITY, eye: Vec3::ZERO };
        let m = Moment {
            view: Some(Frame { camera, player: Some(me - Vec3::Y * 0.7), light: None, time: 0.0 }),
            guests: vec![
                guest("AvatarHair", F::Lit, other + Vec3::Y * 0.6, 0.2, 80),
                guest("Avatar", F::Lit, other, 0.5, 900),
                guest("Avatar", F::Lit, me, 0.5, 900),
                guest("AvatarGlass", F::Translucent, me + Vec3::new(0.0, 0.5, 0.3), 0.3, 60),
                guest("InstancedMantas", F::Lit, me, 3.0, 5000),
                guest("UnlitAlpha", F::Glow, me, 1.0, 4),
                guest("MeshSh", F::Lit, me, 1.0, 400),
            ],
            ..Default::default()
        };
        let mut all = found(&m);
        all.sort_by_key(|f| f.sort);
        let sorts: Vec<Sort> = all.iter().map(|f| f.sort).collect();
        assert_eq!(sorts, [Sort::You, Sort::Person, Sort::Creature, Sort::Effect, Sort::Thing]);
        assert_eq!((all[0].parts.len(), all[1].parts.len()), (2, 2));
        assert!(all[1].parts.contains(&0) && all[1].max.y > other.y + 0.7);
        assert_eq!(all[2].name, "InstancedMantasTex");
        // Nobody near the player's place, as in a cutscene.
        let mut alone = m.clone();
        alone.view.as_mut().unwrap().player = Some(me + Vec3::Y * 9.0);
        assert!(found(&alone).iter().all(|f| f.sort != Sort::You));
    }
}
