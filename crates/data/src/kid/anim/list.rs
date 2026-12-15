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
    let _ver = read_u32(bytes, off)?;
    off += 4;
    let n_packs = read_u32(bytes, off)? as usize;
    off += 4;

    for _ in 0..n_packs {
        let pname = read_len_string(bytes, &mut off)?;
        let pack = pname.trim_end_matches(':').to_string();
        let cnt = read_u32(bytes, off)? as usize;
        off += 4;

        for _ in 0..cnt {
            let name = read_len_string(bytes, &mut off)?;
            let f0_1 = read_u32(bytes, off)?;
            let f1_1 = read_u32(bytes, off + 4)?;
            let loop_flag = read_u32(bytes, off + 8)?;
            let speed = read_f32(bytes, off + 12);
            let n_ev1 = read_u32(bytes, off + 27)? as usize;
            let n_ev2 = read_u32(bytes, off + 31)? as usize;
            off += 35;
            for _ in 0..n_ev1 {
                off += 4;
                let l1 = read_u32(bytes, off)? as usize;
                off += 4 + l1 + 37;
            }
            let mut particle_events = Vec::with_capacity(n_ev2.min(bytes.len() / 30));
            for _ in 0..n_ev2 {
                let ev_start = read_u32(bytes, off)?;
                let ev_end = read_u32(bytes, off + 4)?;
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
    let bytes = std::fs::read(path)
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
}

/// `PropClipMarks` for every prop pack in `AnimationList.dat`, keyed by pack (= mesh) name.
pub fn parse_prop_clip_marks(path: &Path) -> Result<HashMap<String, PropClipMarks>> {
    let bytes = std::fs::read(path)
        .with_context(|| format!("failed to read {}", path.display()))?;
    let mut out: HashMap<String, PropClipMarks> = HashMap::new();
    walk_animation_list(&bytes, |line| {
        if line.pack.starts_with("CharKidAnim") {
            return;
        }
        let nl = line.name.to_ascii_lowercase();
        if !nl.ends_with("hold") {
            return;
        }
        let frame = line.f1_1.saturating_sub(1);
        let marks = out.entry(line.pack).or_default();
        if nl.contains("takeout") {
            marks.open_hold.get_or_insert(frame);
        } else if nl.contains("close") || nl.contains("putback") {
            marks.closed_hold.get_or_insert(frame);
        }
    })?;
    Ok(out)
}

/// `AnimationList.dat` under Sky's `data/assets` directory.
pub fn find_animation_list(assets_root: &Path) -> Option<PathBuf> {
    walk_bins(assets_root)
        .into_iter()
        .find(|p| p.file_name().and_then(|s| s.to_str()) == Some("AnimationList.dat"))
}
