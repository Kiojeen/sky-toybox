//! Reading `AnimationList.dat`: clip ranges, sounds and particles.

use super::*;

/// One clip line of `AnimationList.dat`, frames still 1-based as stored.
struct AnimListLine {
    pack: String,
    name: String,
    f0_1: u32,
    f1_1: u32,
    loop_flag: u32,
    speed: f32,
    particle_events: Vec<AnimParticleEvent>,
}

/// Walk every clip line of `AnimationList.dat`, including the packs that live in prop meshes.
fn walk_animation_list(bytes: &[u8], mut visit: impl FnMut(AnimListLine)) -> Result<()> {
    let mut off = 0usize;
    let _ver = u32_at(bytes, off)?;
    off += 4;
    let n_packs = u32_at(bytes, off)? as usize;
    off += 4;

    for _ in 0..n_packs {
        let pname = read_len_string(bytes, &mut off)?;
        let pack = pname.trim_end_matches(':').to_string();
        let cnt = u32_at(bytes, off)? as usize;
        off += 4;

        for _ in 0..cnt {
            let name = read_len_string(bytes, &mut off)?;
            let f0_1 = u32_at(bytes, off)?;
            let f1_1 = u32_at(bytes, off + 4)?;
            let loop_flag = u32_at(bytes, off + 8)?;
            let speed = read_f32(bytes, off + 12);
            let n_ev1 = u32_at(bytes, off + 27)? as usize;
            let n_ev2 = u32_at(bytes, off + 31)? as usize;
            off += 35;
            for _ in 0..n_ev1 {
                off += 4;
                let l1 = u32_at(bytes, off)? as usize;
                off += 4 + l1 + 37;
            }
            let mut particle_events = Vec::with_capacity(n_ev2.min(bytes.len() / 30));
            for _ in 0..n_ev2 {
                let ev_start = u32_at(bytes, off)?;
                let ev_end = u32_at(bytes, off + 4)?;
                off += 8;
                let effect_name = read_len_string(bytes, &mut off)?;
                let bone_name = read_len_string(bytes, &mut off)?;
                let offset = read_vec3_f32(bytes, off);
                off += 22;
                if !effect_name.is_empty() {
                    particle_events.push(AnimParticleEvent {
                        start_frame: ev_start,
                        end_frame: ev_end.max(ev_start),
                        effect_name,
                        bone_name,
                        offset,
                    });
                }
            }
            visit(AnimListLine {
                pack: pack.clone(),
                name,
                f0_1,
                f1_1,
                loop_flag,
                speed,
                particle_events,
            });
        }
    }
    Ok(())
}

pub fn parse_animation_list(
    path: &Path,
    pack_paths: &HashMap<String, PathBuf>,
) -> Result<Vec<AnimEntryMeta>> {
    let bytes = crate::files::read(path)
        .with_context(|| format!("failed to read {}", path.display()))?;
    let mut out = Vec::new();
    walk_animation_list(&bytes, |line| {
        if !pack_paths.contains_key(&line.pack) || is_internal_variant(&line.pack, &line.name) {
            return;
        }
        let start_frame = line.f0_1.saturating_sub(1);
        let end_frame = line.f1_1.saturating_sub(1).max(start_frame);
        out.push(AnimEntryMeta {
            category: classify_anim(&line.pack, &line.name, start_frame, end_frame),
            display_name: humanize_anim_name(&line.name),
            pack_name: line.pack,
            name: line.name,
            start_frame,
            end_frame,
            is_loop: line.loop_flag != 0,
            speed: line.speed,
            particle_events: line.particle_events,
        });
    })?;
    Ok(out)
}

/// Held frames of the clip a rigged prop carries in its own skeleton, from the `AnimationList.dat`
/// pack named after the prop's mesh. Frames are 0-based into that embedded clip.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct PropClipMarks {
    /// Last frame of the take-out clip: the prop as used in hand (an umbrella's open canopy,
    /// `umbrellatakeoutPropHold`).
    pub open_hold: Option<u32>,
    /// The pose the prop keeps while stowed (`umbrellaCloseHold`, `...PutBackPropHold`).
    pub closed_hold: Option<u32>,
    /// First frame of the take-out clip: the prop as it lay on the back before the kid reached for
    /// it. A piano or xylophone folded flat starts there; the put-back hold frame of some packs
    /// falls a frame before the clip has finished folding.
    pub stowed: Option<u32>,
}

/// What `AnimationList.dat` says about the clips rigged props carry.
#[derive(Clone, Debug, Default)]
pub struct PropClipTable {
    by_pack: HashMap<String, PropClipMarks>,
    /// The same marks by the lower-case name of the prop's take-out clip (`pianotakeoutprop`), for
    /// reskins whose own mesh has no pack: a second piano folds like the first.
    by_take_out: HashMap<String, PropClipMarks>,
}

impl PropClipTable {
    /// The marks for a prop's mesh, or failing that those of the prop that shares its take-out
    /// movement (`take_out` is the item's `takeOutAnimSeq`, as `PianoTakeOut`).
    pub fn find(&self, mesh: &str, take_out: Option<&str>) -> Option<PropClipMarks> {
        self.by_pack.get(mesh).copied().filter(|m| m.stowed.is_some() || m.closed_hold.is_some()).or_else(|| {
            let key = format!("{}prop", take_out?.to_ascii_lowercase());
            self.by_take_out.get(&key).copied()
        }).or_else(|| self.by_pack.get(mesh).copied())
    }
}

/// The marks of every prop pack in `AnimationList.dat`, by pack (= mesh) name and by take-out clip.
pub fn parse_prop_clip_marks(path: &Path) -> Result<PropClipTable> {
    let bytes = crate::files::read(path)
        .with_context(|| format!("failed to read {}", path.display()))?;
    let mut table = PropClipTable::default();
    // Per pack, the lower-case name of its take-out clip, to key the marks by once they are whole.
    let mut take_outs: Vec<(String, String)> = Vec::new();
    walk_animation_list(&bytes, |line| {
        if line.pack.starts_with("CharKidAnim") {
            return;
        }
        let nl = line.name.to_ascii_lowercase();
        let marks = table.by_pack.entry(line.pack.clone()).or_default();
        if nl.contains("takeout") && !nl.ends_with("hold") {
            let first = line.f0_1.saturating_sub(1);
            marks.stowed = Some(marks.stowed.map_or(first, |f| f.min(first)));
            if nl.ends_with("prop") {
                take_outs.push((line.pack, nl));
            }
        } else if nl.ends_with("hold") {
            let frame = line.f1_1.saturating_sub(1);
            if nl.contains("takeout") {
                marks.open_hold.get_or_insert(frame);
            } else if nl.contains("close") || nl.contains("putback") {
                marks.closed_hold.get_or_insert(frame);
            }
        }
    })?;
    for (pack, clip) in take_outs {
        if let Some(marks) = table.by_pack.get(&pack) {
            table.by_take_out.entry(clip).or_insert(*marks);
        }
    }
    Ok(table)
}

/// `AnimationList.dat` under Sky's `data/assets` directory.
pub fn find_animation_list(assets_root: &Path) -> Option<PathBuf> {
    walk_bins(assets_root)
        .into_iter()
        .find(|p| p.file_name().and_then(|s| s.to_str()) == Some("AnimationList.dat"))
}
