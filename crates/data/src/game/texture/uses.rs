//! Which levels use which textures, in a form that can be kept on disk.
//!
//! [`UsageIndex`](super::catalog::UsageIndex) knows outfits at once, but levels have to be
//! parsed for it, which takes seconds. This table holds just that part, by level id.

use anyhow::Result;
use serde::{Deserialize, Serialize};
use std::collections::{BTreeMap, BTreeSet};

use super::defs::ImageDefs;
use crate::game::install::LevelInfo;
use crate::game::level::Level;
use crate::game::progress::Progress;

/// A level and how it uses one texture.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct LevelUse {
    /// [`LevelInfo::id`].
    pub level: String,
    /// `diffuse`, `normal`, `light`...
    pub roles: Vec<String>,
}

/// Lower-case file stem → the levels that use it.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct LevelUses {
    by_stem: BTreeMap<String, Vec<LevelUse>>,
}

impl LevelUses {
    /// Parses every level, on several threads. A level that cannot be read is left out.
    pub fn scan(levels: &[LevelInfo], defs: &ImageDefs, progress: &Progress) -> Result<Self> {
        progress.set_stage("Reading levels", levels.len());
        let found = crate::par::map(levels, |info| {
            let mut uses: BTreeMap<String, BTreeSet<&'static str>> = BTreeMap::new();
            if progress.is_cancelled() {
                return uses;
            }
            for obj in Level::load(info).map(|l| l.objects).unwrap_or_default() {
                let p = &obj.params;
                for (role, tex) in [("diffuse", &p.diffuse1), ("second diffuse", &p.diffuse2), ("normal", &p.normal), ("light", &p.light)] {
                    if let Some(name) = tex.as_deref().filter(|s| !s.is_empty()) {
                        uses.entry(defs.resolve(name).to_ascii_lowercase()).or_default().insert(role);
                    }
                }
            }
            progress.step();
            uses
        });
        progress.check_cancelled()?;
        let mut by_stem: BTreeMap<String, Vec<LevelUse>> = BTreeMap::new();
        for (info, uses) in levels.iter().zip(found) {
            for (stem, roles) in uses {
                let roles = roles.into_iter().map(str::to_string).collect();
                by_stem.entry(stem).or_default().push(LevelUse { level: info.id.clone(), roles });
            }
        }
        Ok(Self { by_stem })
    }

    pub fn of(&self, stem: &str) -> &[LevelUse] {
        self.by_stem.get(&stem.to_ascii_lowercase()).map(Vec::as_slice).unwrap_or_default()
    }

    pub fn is_empty(&self) -> bool {
        self.by_stem.is_empty()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn knows_the_levels_of_a_texture() {
        let Some(root) = crate::testing::game_root("level_uses") else { return };
        let levels = crate::game::install::discover_levels(&crate::game::install::assets_dir(&root));
        let defs = ImageDefs::load(&crate::game::install::assets_dir(&root).join("initial/Data/Resources/ImageDefs.lua"));
        let few: Vec<LevelInfo> = levels.into_iter().take(6).collect();
        let uses = LevelUses::scan(&few, &defs, &Progress::default()).unwrap();
        assert!(!uses.is_empty());
        let (stem, list) = uses.by_stem.iter().next().unwrap();
        assert_eq!(uses.of(&stem.to_uppercase()), list.as_slice());
        assert!(few.iter().any(|l| l.id == list[0].level));
        let cancelled = Progress::default();
        cancelled.request_cancel();
        assert!(LevelUses::scan(&few, &defs, &cancelled).is_err());
    }
}
