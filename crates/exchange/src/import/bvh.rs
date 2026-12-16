//! Biovision Hierarchy, the plain text format of motion capture.

use super::moves::{Joint, Recorded};
use anyhow::{Context, Result, bail, ensure};
use data::kid::motion::{MAX_FRAMES, RATE};
use glam::{Quat, Vec3};

const MAX_JOINTS: usize = 2000;

#[derive(Clone, Copy)]
enum Channel {
    Move(usize),
    Turn(Vec3),
}

/// The skeleton in its rest pose, where nothing is turned, and the recording.
pub(super) fn read(text: &str) -> Result<(Vec<Joint>, Recorded)> {
    let mut words = text.split_whitespace();
    let mut next = |what: &str| words.next().with_context(|| format!("the file ends before {what}"));
    ensure!(next("its skeleton")?.eq_ignore_ascii_case("HIERARCHY"), "this is not a BVH file");
    let mut joints: Vec<Joint> = Vec::new();
    let mut offsets: Vec<Vec3> = Vec::new();
    let mut channels: Vec<(usize, Channel)> = Vec::new();
    // What is open: a joint, or nothing for the end of a limb.
    let mut open: Vec<Option<usize>> = Vec::new();
    let number = |w: &str| -> Result<f32> { w.parse::<f32>().ok().filter(|v| v.is_finite()).with_context(|| format!("“{w}” is not a number")) };
    loop {
        let w = next("the movement")?;
        match w.to_ascii_uppercase().as_str() {
            "ROOT" | "JOINT" => {
                ensure!(joints.len() < MAX_JOINTS, "the skeleton has too many joints");
                let mut name = next("a joint's name")?.to_owned();
                // Some programs write names with spaces in them.
                loop {
                    match next("a joint")? {
                        "{" => break,
                        more => {
                            name.push(' ');
                            name.push_str(more);
                        }
                    }
                }
                let parent = open.iter().rev().find_map(|o| *o);
                open.push(Some(joints.len()));
                joints.push(Joint { name, parent, place: Vec3::ZERO, turn: Quat::IDENTITY });
                offsets.push(Vec3::ZERO);
            }
            "END" => {
                next("the end of a limb")?;
                ensure!(next("the end of a limb")? == "{", "a bracket is missing in the skeleton");
                open.push(None);
            }
            "OFFSET" => {
                let v = Vec3::new(number(next("an offset")?)?, number(next("an offset")?)?, number(next("an offset")?)?);
                if let Some(Some(j)) = open.last() {
                    offsets[*j] = v;
                }
            }
            "CHANNELS" => {
                let n: usize = next("the channels")?.parse().context("the channels have no count")?;
                let Some(Some(j)) = open.last().copied() else { bail!("channels outside a joint") };
                ensure!(n <= 6, "a joint has {n} channels");
                for _ in 0..n {
                    let c = next("a channel")?.to_ascii_lowercase();
                    let axis = match c.as_bytes().first() {
                        Some(b'x') => 0,
                        Some(b'y') => 1,
                        Some(b'z') => 2,
                        _ => bail!("unknown channel {c}"),
                    };
                    let kind = if c.ends_with("position") {
                        Channel::Move(axis)
                    } else if c.ends_with("rotation") {
                        Channel::Turn(Vec3::AXES[axis])
                    } else {
                        bail!("unknown channel {c}")
                    };
                    channels.push((j, kind));
                }
            }
            "}" => {
                open.pop().context("a bracket too many in the skeleton")?;
            }
            "MOTION" => break,
            _ => bail!("“{w}” was not expected in the skeleton"),
        }
    }
    ensure!(!joints.is_empty() && !channels.is_empty(), "the file holds no movement");
    for i in 0..joints.len() {
        joints[i].place = offsets[i] + joints[i].parent.map_or(Vec3::ZERO, |p| joints[p].place);
    }
    ensure!(next("the frames")?.eq_ignore_ascii_case("Frames:"), "the number of frames is missing");
    let frames: usize = next("the frames")?.parse().context("the number of frames is missing")?;
    next("the pace")?;
    next("the pace")?;
    let step = number(next("the pace")?)?;
    ensure!(frames > 0 && (1e-4..=10.0).contains(&step), "the file holds no movement");

    // Only as much as an animation may hold is read.
    let wanted = ((frames - 1) as f64 * step as f64 * RATE as f64).round() as usize + 1;
    let cut = wanted > MAX_FRAMES as usize;
    let wanted = wanted.min(MAX_FRAMES as usize);
    let needed = (((wanted - 1) as f32 / RATE / step).ceil() as usize + 1).min(frames);
    let mut poses: Vec<(Vec<Quat>, Vec<Vec3>)> = Vec::new();
    for _ in 0..needed {
        let mut turns = vec![Quat::IDENTITY; joints.len()];
        let mut moves = vec![None::<Vec3>; joints.len()];
        let mut whole = true;
        for (j, c) in &channels {
            let Some(w) = words.next() else {
                whole = false;
                break;
            };
            let v = number(w)?;
            match c {
                Channel::Move(axis) => moves[*j].get_or_insert(offsets[*j])[*axis] = v,
                Channel::Turn(axis) => turns[*j] *= Quat::from_axis_angle(*axis, v.to_radians()),
            }
        }
        // A recording that was cut short keeps the frames it has.
        if !whole {
            break;
        }
        poses.push((turns, moves.iter().zip(&offsets).map(|(m, o)| m.unwrap_or(*o)).collect()));
    }
    ensure!(!poses.is_empty(), "the file holds no movement");
    let mut rec = Recorded { cut, ..Recorded::default() };
    let wanted = wanted.min(((poses.len() - 1) as f32 * step * RATE).round() as usize + 1);
    for f in 0..wanted {
        let at = (f as f32 / RATE / step).min((poses.len() - 1) as f32);
        let a = at.floor() as usize;
        let b = (a + 1).min(poses.len() - 1);
        let u = at - a as f32;
        let mut turns: Vec<Quat> = Vec::with_capacity(joints.len());
        let mut places: Vec<Vec3> = Vec::with_capacity(joints.len());
        for (j, joint) in joints.iter().enumerate() {
            let (q, p) = (poses[a].0[j].slerp(poses[b].0[j], u), poses[a].1[j].lerp(poses[b].1[j], u));
            match joint.parent {
                Some(up) => {
                    places.push(places[up] + turns[up] * p);
                    turns.push((turns[up] * q).normalize());
                }
                None => {
                    places.push(p);
                    turns.push(q.normalize());
                }
            }
        }
        rec.turns.push(turns);
        rec.places.push(places);
    }
    Ok((joints, rec))
}
