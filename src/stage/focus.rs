//! Where a film's lens focuses: on a kid, unless a key gives a distance.

use super::film::{aim, place_of};
use crate::core::{Kid, Scene};
use film::camera::Pose;
use film::{FocusOn, Shot};
use glam::Vec3;
use render::stage::Lens;

/// Height of a kid's face above its feet, studio units at scale 1.
const FACE: f32 = 9.6;
/// How far a kid, its cape and what it holds reach from its middle toward or away from the
/// camera, studio units at scale 1: all of that stays sharp.
const REACH: f32 = 4.0;

/// The lens blur of `shot` at `t` seconds, filmed from `pose`. `None` keeps everything sharp.
pub fn lens(shot: &Shot, scene: &Scene, pose: &Pose, t: f32) -> Option<Lens> {
    if pose.f_stop <= 0.0 {
        return None;
    }
    if pose.focus > 0.0 {
        return Some(Lens::new(pose.f_stop, pose.focus));
    }
    let Some(kid) = subject(shot, scene) else { return Some(Lens::new(pose.f_stop, pose.focus_distance())) };
    let at = |k: &Kid| {
        let place = place_of(shot.role(k.id), k, t);
        let d = depth(pose, Vec3::from(place.offset) + Vec3::Y * FACE * place.scale);
        (d, REACH * place.scale)
    };
    let (focus, reach) = at(kid);
    let (mut near, mut far) = (focus - reach, focus + reach);
    if shot.camera.focus_on == FocusOn::Everyone {
        for (d, r) in shown(shot, scene).map(at).filter(|(d, _)| *d > 1.0) {
            (near, far) = (near.min(d - r), far.max(d + r));
        }
    }
    Some(Lens { f_stop: pose.f_stop, focus, sharp: [focus - near.max(1.0), far - focus] })
}

fn shown<'a>(shot: &'a Shot, scene: &'a Scene) -> impl Iterator<Item = &'a Kid> {
    scene.kids.iter().filter(|k| k.visible && !shot.hides(k.id))
}

/// The kid a key that focuses on kids keeps sharp: the one chosen, the one the camera looks at
/// or travels with, or else the one it points at.
pub fn subject<'a>(shot: &'a Shot, scene: &'a Scene) -> Option<&'a Kid> {
    let chosen = match shot.camera.focus_on {
        FocusOn::Kid(id) => Some(id),
        _ => None,
    };
    let named = [chosen, shot.camera.look_at, shot.camera.follow].into_iter().flatten();
    named.filter_map(|id| shown(shot, scene).find(|k| k.id == id)).next().or_else(|| pointed_at(shot, scene))
}

/// The kid nearest the middle of the picture when the shot begins: who the shot is of. Judged
/// once, so the focus does not jump between kids that cross.
fn pointed_at<'a>(shot: &'a Shot, scene: &'a Scene) -> Option<&'a Kid> {
    let p = aim(shot, scene, 0.0);
    let eye = Vec3::from(p.eye);
    let ahead = (Vec3::from(p.target) - eye).normalize_or_zero();
    let near_middle = |k: &'a Kid| {
        let at = place_of(shot.role(k.id), k, 0.0);
        let to = Vec3::from(at.offset) + Vec3::Y * FACE * at.scale - eye;
        (to.dot(ahead) > 0.5).then(|| (to.normalize_or_zero().dot(ahead), k))
    };
    shown(shot, scene).filter_map(near_middle).max_by(|a, b| a.0.total_cmp(&b.0)).map(|(_, k)| k)
}

/// How far `at` is in front of the camera along the way it looks, which is what a lens focuses
/// by, in studio units.
fn depth(pose: &Pose, at: Vec3) -> f32 {
    let eye = Vec3::from(pose.eye);
    let ahead = (Vec3::from(pose.target) - eye).normalize_or(Vec3::Z);
    (at - eye).dot(ahead).max(1.0)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::core::Project;
    use film::camera::CameraTrack;
    use film::{Mark, Role};

    #[test]
    fn the_lens_follows_the_kid_it_is_on() {
        let mut p = Project::starter();
        let other = p.new_kid("Moth");
        let scene = p.scene_mut();
        scene.kids.push(other);
        scene.kids[0].at.offset = [0.0, 0.0, 0.0];
        scene.kids[1].at.offset = [5.0, 0.0, 40.0];
        let (near, far) = (scene.kids[0].id, scene.kids[1].id);
        let scene = p.scene().clone();
        let pose = Pose { eye: [0.0, 9.6, -30.0], target: [0.0, 9.6, 0.0], f_stop: 2.0, ..Pose::default() };
        let json = serde_json::json!({ "id": 1, "name": "", "scene": scene.id, "secs": 2.0 });
        let mut shot: Shot = serde_json::from_value(json).unwrap();
        shot.camera = CameraTrack::still(pose);
        // The kid in the middle of the picture, 30 units ahead.
        assert_eq!(subject(&shot, &scene).map(|k| k.id), Some(near));
        assert!((lens(&shot, &scene, &pose, 0.0).unwrap().focus - 30.0).abs() < 0.01);
        // A kid walking away keeps its focus.
        let mark = |t, z| Mark { t, pos: [0.0, 0.0, z], yaw_deg: None };
        shot.roles.push(Role { path: vec![mark(0.0, 0.0), mark(2.0, 20.0)], ..Role::new(near) });
        assert!((lens(&shot, &scene, &pose, 2.0).unwrap().focus - 50.0).abs() < 0.01);
        // The kid chosen, a distance, or no blur at all.
        shot.camera.focus_on = FocusOn::Kid(far);
        let on_far = lens(&shot, &scene, &pose, 0.0).unwrap();
        assert!((on_far.focus - 70.0).abs() < 0.01 && on_far.sharp == [REACH; 2], "{on_far:?}");
        // Every kid: sharp from the near one to the far one.
        shot.camera.focus_on = FocusOn::Everyone;
        let both = lens(&shot, &scene, &pose, 0.0).unwrap();
        assert!((both.focus - both.sharp[0] - 26.0).abs() < 0.01 && (both.focus + both.sharp[1] - 74.0).abs() < 0.01, "{both:?}");
        assert_eq!(lens(&shot, &scene, &Pose { focus: 12.0, ..pose }, 0.0).unwrap().focus, 12.0);
        assert_eq!(lens(&shot, &scene, &Pose { f_stop: 0.0, ..pose }, 0.0), None);
    }
}
