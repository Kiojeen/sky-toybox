//! What a held prop does: the clips for taking it out, holding, using and putting it away, and
//! the game's own word for what it is for.

use super::*;

/// The clips a prop brings, by name. The game writes them with a capital (`HarpTakeOut`) and the
/// list with a small letter (`harpTakeOut`); [`AnimLibrary::kid_clip`] finds one either way.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct PropActions {
    pub take_out: Option<String>,
    /// The stance the kid keeps with the prop out.
    pub hold: Option<String>,
    /// The loop for using it fast: strumming, blowing, shooting.
    pub play: Option<String>,
    pub put_back: Option<String>,
}

impl PropActions {
    pub fn is_empty(&self) -> bool {
        self.take_out.is_none() && self.hold.is_none() && self.play.is_none() && self.put_back.is_none()
    }

    /// The clips in the order a kid goes through them, with a word for each.
    pub fn steps(&self) -> [(&'static str, Option<&str>); 4] {
        [("Take out", self.take_out.as_deref()), ("Hold", self.hold.as_deref()), ("Play", self.play.as_deref()), ("Put away", self.put_back.as_deref())]
    }
}

impl crate::kid::anim::AnimLibrary {
    /// The kid's clip of that name, ignoring case. Props also have clips for their own skeleton
    /// (`Prop_Umbrella`, `CharSkyKid_Prop_*`), which are not for the kid, so those come last.
    pub fn kid_clip(&self, name: &str) -> Option<&crate::kid::anim::AnimEntryMeta> {
        let own_pack = |e: &&crate::kid::anim::AnimEntryMeta| e.pack_name.starts_with("CharKidAnim");
        let same = || self.all_entries.iter().filter(|e| e.name.eq_ignore_ascii_case(name));
        same().find(own_pack).or_else(|| same().next())
    }
}

/// What the game lets a player do with a prop.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum PropUse {
    /// Plays notes. `family` is `melody`, `wind`, `drums`, `bass` or the name of an odd one.
    Instrument { family: String },
    /// Opens the umbrella, the camera or a similar tool from a menu.
    Tool { name: String },
    /// A staff that shoots sparks.
    Fireworks,
    /// Anything else the game attaches to it, by the game's event name.
    Other(String),
}

impl PropUse {
    /// A short line for a tooltip or a list: "Instrument, wind".
    pub fn label(&self) -> String {
        match self {
            Self::Instrument { family } => format!("Instrument, {}", family_word(family)),
            Self::Tool { name } => format!("Tool, {}", crate::world::source::sentence(name).to_lowercase()),
            Self::Fireworks => "Shoots sparks".to_string(),
            Self::Other(e) => crate::world::source::sentence(e.strip_prefix("Social").unwrap_or(e)),
        }
    }
}

/// Families as the game spells them: `melody`, `wind`, `drums`, `bass`, and the odd `Violin`
/// (which cellos and cymbals use too) and `FortuneDrum`.
fn family_word(family: &str) -> String {
    crate::world::source::sentence(family).to_lowercase()
}

impl RawOutfitDef {
    pub fn prop_actions(&self) -> PropActions {
        let name = |s: &Option<String>| s.clone().filter(|n| !n.is_empty() && n != "None");
        PropActions {
            take_out: name(&self.take_out_anim_seq),
            hold: name(&self.idle_anim),
            play: name(&self.fast_play_anim_seq),
            put_back: name(&self.put_back_anim_seq),
        }
    }

    /// The first ability that says what a prop is for. Placeable props (`SocialPlaceable`), which
    /// are only put down in a shared space, have none.
    pub fn prop_use(&self) -> Option<PropUse> {
        self.abilities.iter().find_map(|a| match a.event.as_str() {
            "SocialInstrument" => Some(PropUse::Instrument { family: if a.kind.is_empty() { "melody".into() } else { a.kind.clone() } }),
            "SocialPropMenu" if !a.prop_event.is_empty() => Some(PropUse::Tool { name: a.prop_event.clone() }),
            "SocialFireworksMenu" => Some(PropUse::Fireworks),
            "SocialPlaceable" | "" => None,
            other => Some(PropUse::Other(other.to_string())),
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn raw(json: &str) -> RawOutfitDef {
        serde_json::from_str(json).unwrap()
    }

    #[test]
    fn an_instrument_brings_its_clips() {
        let r = raw(r#"{"name":"Harp","type":"prop","takeOutAnimSeq":"HarpTakeOut","putBackAnimSeq":"HarpPutBack","fastPlayAnimSeq":"HarpFastPlayLoop","idleAnim":"harpIdlePose","abilities":[{"event":"SocialInstrument","type":"melody"}]}"#);
        let a = r.prop_actions();
        assert_eq!(a.steps().map(|(_, n)| n), [Some("HarpTakeOut"), Some("harpIdlePose"), Some("HarpFastPlayLoop"), Some("HarpPutBack")]);
        assert_eq!(r.prop_use().unwrap().label(), "Instrument, melody");
    }

    #[test]
    fn menus_and_placeables() {
        let umbrella = raw(r#"{"name":"U","abilities":[{"event":"SocialPropMenu","prop_event":"PhotographyCamera"}]}"#);
        assert_eq!(umbrella.prop_use().unwrap().label(), "Tool, photography camera");
        let staff = raw(r#"{"name":"S","abilities":[{"event":"SocialFireworksMenu"}]}"#);
        assert_eq!(staff.prop_use(), Some(PropUse::Fireworks));
        let rock = raw(r#"{"name":"R","abilities":[{"event":"SocialPlaceable"}]}"#);
        assert_eq!(rock.prop_use(), None);
        assert!(rock.prop_actions().is_empty());
        let odd = raw(r#"{"name":"O","abilities":[{"event":"SocialToggleAntlerHelmOrb"}]}"#);
        assert_eq!(odd.prop_use().unwrap().label(), "Toggle antler helm orb");
    }

    #[test]
    fn blank_and_none_names_are_missing() {
        let r = raw(r#"{"name":"X","idleAnim":"None","takeOutAnimSeq":""}"#);
        assert!(r.prop_actions().is_empty());
    }

    /// Every clip a prop names is in the animation list, but for a few the game never shipped.
    #[test]
    fn the_game_props_name_clips_that_exist() {
        let Some(root) = crate::testing::game_root("the_game_props_name_clips_that_exist") else { return };
        let catalog = AssetCatalog::load(&root).unwrap();
        let lib = crate::kid::anim::AnimLibrary::load(&root.join("data")).unwrap();
        let has = |n: &str| lib.kid_clip(n).is_some_and(|e| e.pack_name.starts_with("CharKidAnim"));
        let (mut with, mut missing, mut instruments) = (0, Vec::new(), 0);
        for it in catalog.items.iter().filter(|i| i.slot == OutfitSlot::Prop && i.raw.in_closet) {
            let a = it.raw.prop_actions();
            if a.is_empty() {
                continue;
            }
            with += 1;
            instruments += usize::from(matches!(it.raw.prop_use(), Some(PropUse::Instrument { .. })));
            for (step, name) in a.steps() {
                if let Some(n) = name.filter(|n| !has(n)) {
                    missing.push(format!("{}: {step} {n}", it.name));
                }
            }
        }
        eprintln!("{with} props with clips, {instruments} instruments");
        assert!(with >= 60 && instruments >= 30);
        // A few clips are named in the table and were never made, or sit in no pack.
        assert!(missing.len() <= 8, "{} missing: {:?}", missing.len(), &missing[..missing.len().min(12)]);
        let harp = lib.kid_clip("HarpTakeOut").unwrap();
        assert_eq!((harp.name.as_str(), harp.pack_name.as_str()), ("harpTakeOut", "CharKidAnimProps"));
        eprintln!("{} missing: {:?}", missing.len(), missing);
    }

    /// Every prop the closet shows on the back says where: an offset in the cape's frame, and for
    /// the ones with a skeleton of their own, the frame of their clip that stows them.
    #[test]
    fn every_back_prop_resolves_where_it_is_stowed() {
        let Some(root) = crate::testing::game_root("every_back_prop_resolves_where_it_is_stowed") else { return };
        let catalog = AssetCatalog::load(&root).unwrap();
        let (mut on_back, mut folding) = (0, 0);
        for it in catalog.items.iter().filter(|i| i.slot == OutfitSlot::Prop && i.raw.in_closet && i.raw.shows_on_back()) {
            on_back += 1;
            let off = it.raw.prop_offset.unwrap_or_else(|| panic!("{} has no propOffset", it.name));
            // Offsets are in the cape root bone's frame, in metres of the rig: a few units at most.
            assert!(off.iter().all(|v| v.abs() < 12.0), "{}: propOffset {off:?}", it.name);
            if it.folds_on_back() {
                folding += 1;
                let marks = it.prop_clip.expect("marks");
                assert!(marks.stowed.is_some() || marks.closed_hold.is_some(), "{} has no stowed frame", it.name);
            }
        }
        // The pianos fold at the start of their take-out clip, umbrellas at their close hold.
        let frame = |name: &str| catalog.items[catalog.by_name[name]].folded_frame();
        assert_eq!(frame("CharSkyKid_Prop_APPiano_01"), 1);
        assert_eq!(frame("CharSkyKid_Prop_APPiano_02"), 1);
        assert_eq!(frame("CharSkyKid_Prop_Umbrella"), 48);
        eprintln!("{on_back} props on the back, {folding} with a folding clip");
        assert!(on_back > 150 && folding >= 10);
    }
}
