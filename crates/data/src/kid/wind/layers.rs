//! The game's additive wind clips.

use super::*;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum Group {
    Cape,
    Hair,
}

/// One bone's keys from every wind layer.
#[derive(Clone, Debug)]
pub(super) struct BoneLayer {
    pub(super) group: Group,
    /// Neutral flutter.
    pub(super) m: Vec<Quat>,
    /// Blown back (+Z), forward (-Z), to the kid's left (-X) and right (+X).
    pub(super) dirs: [Vec<Quat>; 4],
    pub(super) storm: Option<Vec<Quat>>,
}

/// Sky's wind clips, by bone name.
#[derive(Clone, Debug, Default)]
pub struct WindLayers {
    pub(super) bones: HashMap<String, BoneLayer>,
}

fn wind_group(name: &str) -> Option<Group> {
    let l = name.to_ascii_lowercase();
    if l.ends_with("aux") || l == "m_chestwing" || l == "m_haircenter" {
        return None;
    }
    if l.contains("wing") || l.contains("cap") {
        Some(Group::Cape)
    } else if l.contains("hair") {
        Some(Group::Hair)
    } else {
        None
    }
}

impl WindLayers {
    /// Read the wind clips from `CharKidAnimAdd`. `None` when the pack or its clips are missing.
    pub fn from_library(lib: &mut crate::kid::anim::AnimLibrary) -> Option<Self> {
        let mut clip = |name: &str| -> Option<HashMap<String, Vec<Quat>>> {
            Some(lib.clip_key_rotations(ADD_PACK, name)?.into_iter().collect())
        };
        let mut bones = HashMap::new();
        for (prefix, group) in [("cape", Group::Cape), ("hair", Group::Hair)] {
            let m = clip(&format!("{prefix}WaveM"))?;
            let f = clip(&format!("{prefix}WaveF"))?;
            let b = clip(&format!("{prefix}WaveB"))?;
            let l = clip(&format!("{prefix}WaveL"))?;
            let r = clip(&format!("{prefix}WaveR"))?;
            let storm = if group == Group::Cape { clip("capeStormAdd") } else { None };
            for (name, keys) in &m {
                if wind_group(name) != Some(group) {
                    continue;
                }
                let moves = keys.iter().any(|q| q.angle_between(Quat::IDENTITY) > 1e-3);
                let get = |c: &HashMap<String, Vec<Quat>>| c.get(name).cloned().filter(|k| !k.is_empty());
                let (Some(fk), Some(bk), Some(lk), Some(rk)) = (get(&f), get(&b), get(&l), get(&r)) else {
                    continue;
                };
                if !moves || keys.is_empty() {
                    continue;
                }
                let storm = storm.as_ref().and_then(get).filter(|k| k.iter().any(|q| q.angle_between(Quat::IDENTITY) > 1e-3));
                bones.insert(
                    name.clone(),
                    BoneLayer { group, m: keys.clone(), dirs: [fk, bk, lk, rk], storm },
                );
            }
        }
        (!bones.is_empty()).then_some(Self { bones })
    }

}

static LAYERS: RwLock<Option<Arc<WindLayers>>> = RwLock::new(None);

/// Make Sky's wind clips available to every render (static game data, loaded once).
pub fn install_layers(layers: Option<Arc<WindLayers>>) {
    if let Ok(mut g) = LAYERS.write() {
        *g = layers;
    }
}

pub fn installed_layers() -> Option<Arc<WindLayers>> {
    LAYERS.read().ok().and_then(|g| g.clone())
}

// Periodic signals
