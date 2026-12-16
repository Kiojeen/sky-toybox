//! Motion capture text (.bvh): the kid's body joints and how they turn, without any mesh.

use crate::space::export_point;
use anyhow::{Context, Result};
use data::kid::motion::Rest;
use glam::{EulerRot, Mat4, Quat, Vec3};
use std::fmt::Write;
use std::path::Path;

/// The joints that are written and what each hangs from. Parents come first.
const JOINTS: [(&str, &str); 21] = [
    ("M_hip", ""),
    ("M_spine", "M_hip"),
    ("M_chest", "M_spine"),
    ("M_neckRoot", "M_chest"),
    ("M_head", "M_neckRoot"),
    ("L_shoulder", "M_chest"),
    ("L_armRoot", "L_shoulder"),
    ("L_elbow", "L_armRoot"),
    ("L_hand", "L_elbow"),
    ("R_shoulder", "M_chest"),
    ("R_armRoot", "R_shoulder"),
    ("R_elbow", "R_armRoot"),
    ("R_hand", "R_elbow"),
    ("L_legRoot", "M_hip"),
    ("L_knee", "L_legRoot"),
    ("L_foot", "L_knee"),
    ("L_toe", "L_foot"),
    ("R_legRoot", "M_hip"),
    ("R_knee", "R_legRoot"),
    ("R_foot", "R_knee"),
    ("R_toe", "R_foot"),
];
/// Motion capture is in centimetres.
const CM: f32 = 100.0;

/// Writes a movement. `frames` hold the world transform of every bone of `rest` in scene units,
/// for a kid that stands at the middle of the scene and faces ahead.
pub fn write_bvh(rest: &Rest, frames: &[Vec<Mat4>], rate: f32, path: &Path) -> Result<()> {
    let index: Vec<usize> = JOINTS.iter().map(|(b, _)| rest.index(b).with_context(|| format!("the skeleton lacks {b}"))).collect::<Result<_>>()?;
    let place = |p: Vec3| Vec3::from(export_point(p.to_array())) * CM;
    let at: Vec<Vec3> = index.iter().map(|i| place(rest.world()[*i].w_axis.truncate())).collect();
    let up = |k: usize| JOINTS.iter().position(|(b, _)| *b == JOINTS[k].1);
    let mut out = String::from("HIERARCHY\n");
    fn joint(out: &mut String, k: usize, depth: usize, at: &[Vec3], up: &dyn Fn(usize) -> Option<usize>) {
        let pad = "\t".repeat(depth);
        let o = up(k).map_or(Vec3::ZERO, |p| at[k] - at[p]);
        let _ = writeln!(out, "{pad}{} {}\n{pad}{{\n{pad}\tOFFSET {:.4} {:.4} {:.4}", if depth == 0 { "ROOT" } else { "JOINT" }, JOINTS[k].0, o.x, o.y, o.z);
        let _ = writeln!(out, "{pad}\tCHANNELS {}Zrotation Xrotation Yrotation", if depth == 0 { "6 Xposition Yposition Zposition " } else { "3 " });
        let children: Vec<usize> = (0..JOINTS.len()).filter(|c| up(*c) == Some(k)).collect();
        for c in &children {
            joint(out, *c, depth + 1, at, up);
        }
        if children.is_empty() {
            // Goes on the way the limb points.
            let o = o * 0.5;
            let _ = writeln!(out, "{pad}\tEnd Site\n{pad}\t{{\n{pad}\t\tOFFSET {:.4} {:.4} {:.4}\n{pad}\t}}", o.x, o.y, o.z);
        }
        let _ = writeln!(out, "{pad}}}");
    }
    joint(&mut out, 0, 0, &at, &up);
    let _ = writeln!(out, "MOTION\nFrames: {}\nFrame Time: {:.7}", frames.len(), 1.0 / rate);
    // Files face +Z, the app's kids -Z.
    let about = Quat::from_rotation_y(std::f32::consts::PI);
    // Depth first, as the skeleton above was written.
    let mut order = Vec::new();
    let mut stack = vec![0usize];
    while let Some(k) = stack.pop() {
        order.push(k);
        stack.extend((0..JOINTS.len()).rev().filter(|c| up(*c) == Some(k)));
    }
    for f in frames {
        let turns: Vec<Quat> = index
            .iter()
            .map(|i| {
                let (_, now, _) = f[*i].to_scale_rotation_translation();
                let (_, then, _) = rest.world()[*i].to_scale_rotation_translation();
                (about * (now * then.inverse()) * about.inverse()).normalize()
            })
            .collect();
        let hip = place(f[index[0]].w_axis.truncate());
        let _ = write!(out, "{:.4} {:.4} {:.4}", hip.x, hip.y, hip.z);
        for &k in &order {
            let local = up(k).map_or(turns[k], |p| turns[p].inverse() * turns[k]);
            let (z, x, y) = local.to_euler(EulerRot::ZXY);
            let _ = write!(out, " {:.4} {:.4} {:.4}", z.to_degrees(), x.to_degrees(), y.to_degrees());
        }
        out.push('\n');
    }
    std::fs::write(path, out).with_context(|| format!("write {}", path.display()))
}
