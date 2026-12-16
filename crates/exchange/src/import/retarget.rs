//! Laying movement made for another skeleton on the kid.
//!
//! What is carried over is how far each joint turns away from the rest pose, about the axes of
//! the body. Limbs also get the difference between the two rest poses (arms that hang in one
//! and reach out in the other), so that they point where they pointed.

use super::moves::{Joint, Recorded};
use anyhow::{Context, Result};
use data::kid::motion::{Rest, Track};
use glam::{Mat3, Quat, Vec3};

/// Each limb bone and the one its length runs to.
const LIMBS: [(&str, &str); 8] = [
    ("L_armRoot", "L_elbow"),
    ("L_elbow", "L_hand"),
    ("R_armRoot", "R_elbow"),
    ("R_elbow", "R_hand"),
    ("L_legRoot", "L_knee"),
    ("L_knee", "L_foot"),
    ("R_legRoot", "R_knee"),
    ("R_knee", "R_foot"),
];

/// The part of the body a joint's name says it is, without its side.
fn part(name: &str) -> Option<&'static str> {
    let has = |words: &[&str]| words.iter().any(|w| name.contains(w));
    // Fingers, twist helpers, eyes and the like are named after the limb they sit on.
    if has(&["thumb", "index", "middle", "ring", "pinky", "little", "finger", "twist", "roll", "eye", "jaw", "end", "ik", "pole", "target", "hair", "cape", "breast", "bust", "skirt", "headtop"]) {
        return None;
    }
    let is = |words: &[&str]| words.contains(&name);
    Some(if is(&["hips", "hip", "pelvis"]) {
        "hip"
    } else if has(&["spine", "chest", "torso", "abdomen"]) {
        "spine"
    } else if has(&["neck"]) {
        "neck"
    } else if has(&["head"]) {
        "head"
    } else if has(&["forearm", "lowerarm", "elbow", "loarm", "armlower"]) {
        "elbow"
    } else if has(&["shoulder", "clavicle", "collar"]) {
        "shoulder"
    } else if has(&["hand", "wrist"]) {
        "hand"
    } else if has(&["upperarm", "uparm", "armupper"]) || is(&["arm"]) {
        "armRoot"
    } else if has(&["upleg", "upperleg", "thigh", "legupper"]) {
        "legRoot"
    } else if has(&["toe", "ball"]) {
        "toe"
    } else if has(&["foot", "ankle"]) {
        "foot"
    } else if has(&["lowerleg", "lowleg", "shin", "calf", "knee", "leglower"]) || is(&["leg"]) {
        "knee"
    } else {
        return None;
    })
}

/// Which side a name says, and the name without that and without what programs put before it.
fn sided(name: &str) -> (Option<char>, String) {
    let tail = name.rsplit([':', '|']).next().unwrap_or(name);
    let mut words: Vec<String> = Vec::new();
    let mut was_lower = false;
    for c in tail.chars() {
        if !c.is_ascii_alphanumeric() {
            words.push(String::new());
            was_lower = false;
            continue;
        }
        if c.is_ascii_uppercase() && was_lower || words.is_empty() {
            words.push(String::new());
        }
        was_lower = c.is_ascii_lowercase() || c.is_ascii_digit();
        if let Some(w) = words.last_mut() {
            w.push(c.to_ascii_lowercase());
        }
    }
    let mut side = None;
    let mut rest = String::new();
    for w in words.iter().map(|w| w.trim_end_matches(|c: char| c.is_ascii_digit())) {
        let (found, left) = match w {
            "l" | "left" => (Some('L'), ""),
            "r" | "right" => (Some('R'), ""),
            _ => match (w.strip_prefix("left"), w.strip_prefix("right")) {
                (Some(x), _) => (Some('L'), x),
                (_, Some(x)) => (Some('R'), x),
                _ => (None, w),
            },
        };
        side = side.or(found);
        if !matches!(left, "mixamorig" | "bip" | "bip001" | "def" | "org" | "mch" | "j" | "jnt" | "joint" | "bone" | "b" | "character" | "c" | "m") {
            rest.push_str(left);
        }
    }
    (side, rest)
}

/// For each bone of the kid that the file knows: its name and the file's joint.
pub(super) fn pair(joints: &[Joint], rest: &Rest) -> Vec<(String, usize)> {
    // Files made by this app name the kid's own bones.
    let own: Vec<(String, usize)> = joints.iter().enumerate().filter(|(_, j)| rest.index(&j.name).is_some()).map(|(i, j)| (j.name.clone(), i)).collect();
    if ["M_hip", "L_armRoot", "R_legRoot"].iter().all(|b| own.iter().any(|(n, _)| n == b)) {
        return own;
    }
    let mut out: Vec<(String, usize)> = Vec::new();
    let mut back: Vec<usize> = Vec::new();
    for (i, j) in joints.iter().enumerate() {
        let (side, name) = sided(&j.name);
        let Some(p) = part(&name) else { continue };
        let bone = match (p, side) {
            ("spine", None) => {
                back.push(i);
                continue;
            }
            ("hip", None) => "M_hip".to_owned(),
            ("neck", None) => "M_neckRoot".to_owned(),
            ("head", None) => "M_neckTop".to_owned(),
            // "LeftHip" is the top of the leg.
            ("hip", Some(s)) => format!("{s}_legRoot"),
            ("shoulder" | "armRoot" | "elbow" | "hand" | "legRoot" | "knee" | "foot" | "toe", Some(s)) => format!("{s}_{p}"),
            _ => continue,
        };
        // The first one down the skeleton is the joint itself.
        if !out.iter().any(|(b, _)| *b == bone) {
            out.push((bone, i));
        }
    }
    // Motion capture names the joints of an arm after where they sit: a "shoulder" that carries
    // the elbow is the upper arm.
    for s in ["L", "R"] {
        let (arm, shoulder) = (format!("{s}_armRoot"), format!("{s}_shoulder"));
        if !out.iter().any(|(b, _)| *b == arm)
            && let Some(x) = out.iter_mut().find(|(b, _)| *b == shoulder)
        {
            x.0 = arm;
        }
    }
    if let (Some(first), Some(last)) = (back.first(), back.last()) {
        out.push(("M_chest".into(), *last));
        if first != last {
            out.push(("M_spine".into(), *first));
        }
    }
    out
}

/// The nearest of the six directions along an axis.
fn axis(v: Vec3) -> Vec3 {
    let a = v.abs();
    if a.x >= a.y && a.x >= a.z {
        Vec3::X * v.x.signum()
    } else if a.y >= a.z {
        Vec3::Y * v.y.signum()
    } else {
        Vec3::Z * v.z.signum()
    }
}

pub(super) fn lay_on(joints: &[Joint], rec: &Recorded, rest: &Rest) -> Result<Track> {
    let pairs = pair(joints, rest);
    let of = |bone: &str| pairs.iter().find(|(b, _)| b == bone).map(|(_, i)| *i);
    let hip = of("M_hip").context("no hips were found in its skeleton")?;
    let (left, right) = (of("L_legRoot"), of("R_legRoot"));
    let (left, right) = left.zip(right).or(of("L_armRoot").zip(of("R_armRoot"))).context("no arms or legs were found in its skeleton. Joints are known by names such as Hips, LeftArm or thigh.R")?;

    // The file's up and left, and from them the turn into the app, where the kid faces -Z.
    let place = |i: usize| joints[i].place;
    let top = ["M_neckTop", "M_neckRoot", "M_chest", "M_spine"].iter().find_map(|b| of(b)).unwrap_or(hip);
    let up = axis((place(top) - place(hip)).try_normalize().unwrap_or(Vec3::Y));
    let side = place(left) - place(right);
    let side = axis((side - up * side.dot(up)).try_normalize().unwrap_or(up.any_orthonormal_vector()));
    let from = Mat3::from_cols(side, up, side.cross(up));
    let to = Mat3::from_cols(Vec3::NEG_X, Vec3::Y, Vec3::NEG_Z);
    let turn = Quat::from_mat3(&(to * from.transpose())).normalize();

    let n = rec.turns.len();
    let mut track = Track::new(n as u32);
    for (bone, j) in &pairs {
        let lean = LIMBS
            .iter()
            .find(|(b, _)| b == bone)
            .and_then(|(b, end)| {
                let ours = (rest.place(end)? - rest.place(b)?).try_normalize()?;
                let theirs = (turn * (place(of(end)?) - place(*j))).try_normalize()?;
                Some(Quat::from_rotation_arc(ours, theirs))
            })
            .unwrap_or(Quat::IDENTITY);
        let away = joints[*j].turn.inverse();
        let turns: Vec<Quat> = rec.turns.iter().map(|f| (turn * (f[*j] * away) * turn.inverse() * lean).normalize()).collect();
        track.set_turns(bone, &turns);
    }
    let low = joints.iter().map(|j| j.place.dot(up)).fold(f32::MAX, f32::min);
    let height = place(hip).dot(up) - low;
    if height > 1e-4 {
        // The kid's lowest joint is its toe, a little above the ground.
        let sole = if of("L_toe").is_some_and(|i| joints[i].name == "L_toe") { 0.0 } else { rest.place("L_toe").map_or(0.0, |p| p.y) };
        let height = height * rest.hip_height() / (rest.hip_height() - sole).max(0.1);
        let ways: Vec<Vec3> = rec.places.iter().map(|f| turn * f[hip]).collect();
        let start = ways.first().copied().unwrap_or_default();
        let mut hips: Vec<Vec3> = ways.iter().map(|p| Vec3::new(p.x - start.x, p.y - height, p.z - start.z) / height).collect();
        // Recorded far above or below a ground at zero: the first frame stands.
        if let Some(first) = hips.first().map(|p| p.y)
            && hips.iter().all(|p| p.y.abs() > 0.8)
        {
            hips.iter_mut().for_each(|p| p.y -= first);
        }
        track.set_hips(&hips);
    }
    Ok(track)
}
