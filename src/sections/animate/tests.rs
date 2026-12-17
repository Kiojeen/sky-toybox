//! Making an animation with the pointer, using it elsewhere, and files there and back.

use super::files::Format;
use super::*;
use crate::core::Section;
use crate::dev::{SIZES, Window};
use egui::{Modifiers, Pos2, pos2};
use std::path::PathBuf;

/// The section with one new animation in it.
fn started(name: &str, size: [f32; 2]) -> Option<Window> {
    let mut w = Window::open(name, size)?;
    w.settle();
    w.app.actions.push(Action::Go(Section::Animate));
    w.frames(4);
    w.settle();
    w.hit("New animation");
    w.frames(4);
    Some(w)
}

fn motion(w: &Window) -> &Motion {
    w.app.session.project.animation(w.app.sections.animate.open).unwrap()
}

/// A wave of the right arm on top of what is there.
fn wave(w: &mut Window) {
    let id = w.app.sections.animate.open;
    let m = w.app.session.project.animation_mut(id).unwrap();
    for (f, raised, hand) in [(0, 0.0, 0.0), (15, 70.0, -20.0), (25, 70.0, 25.0), (35, 70.0, -20.0), (60, 0.0, 0.0)] {
        let mut p = Pose::default();
        p.set("R_armRoot", [0.0, 0.0, raised]);
        p.set("R_elbow", [0.0, 0.0, hand]);
        p.set("M_head", [hand * 0.3, raised * 0.2, 0.0]);
        m.set_key(f, p);
    }
    m.name = "Wave to a friend".into();
    w.frames(4);
}

/// Where a frame is on the timeline, on the line of poses.
fn at(w: &mut Window, f: u32) -> Pos2 {
    let a = w.find("Pose 1").unwrap();
    let first = motion(w).keys[0].frame as f32;
    pos2(a.x + (f as f32 - first) * w.app.sections.animate.line.px(), a.y)
}

fn folder() -> PathBuf {
    let dir = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("target/tests/animate");
    std::fs::create_dir_all(&dir).unwrap();
    dir
}

#[test]
fn animate_at_every_size() {
    for (tag, size) in SIZES {
        let Some(mut w) = Window::open("animate", size) else { return };
        w.settle();
        w.app.actions.push(Action::Go(Section::Animate));
        w.frames(4);
        w.settle();
        if tag == "m" {
            w.shot("animate-empty");
        }
        w.hit("New animation");
        wave(&mut w);
        w.app.sections.animate.at = 15;
        w.settle();
        w.frames(20);
        w.shot(&format!("animate-{tag}"));
        if tag != "m" {
            continue;
        }
        w.tab("Start from");
        w.settle();
        w.pictures();
        w.shot("animate-start");
        w.hit("Export animation");
        w.shot("animate-export");
        w.press(egui::Key::Escape, Modifiers::NONE);
        w.app.actions.push(Action::Go(Section::Film));
        w.settle();
        w.hit("New film");
        w.hit("Add this view as a shot");
        w.tab("Emotes");
        w.pictures();
        w.shot("animate-in-film");
    }
}

#[test]
fn the_pointer_makes_an_animation() {
    let Some(mut w) = started("animate-edit", SIZES[1].1) else { return };
    assert_eq!(motion(&w).keys.len(), 1);
    // Pressing the timeline moves the playhead, K keeps a pose there.
    let p = at(&mut w, 30);
    w.click(p);
    assert_eq!(w.app.sections.animate.at, 30);
    w.press(egui::Key::K, Modifiers::NONE);
    assert_eq!(motion(&w).keys.iter().map(|k| k.frame).collect::<Vec<_>>(), [0, 30]);
    // It is dragged elsewhere in one step to undo.
    let (a, b) = (at(&mut w, 30), at(&mut w, 42));
    w.drag(a, b);
    assert_eq!(motion(&w).keys[1].frame, 42);
    assert_eq!(w.app.sections.animate.at, 42, "the playhead goes along");
    w.press(egui::Key::Z, Modifiers::COMMAND);
    assert_eq!(motion(&w).keys[1].frame, 30);
    // Turning a joint where there is no pose makes one.
    w.app.sections.animate.at = 50;
    let was = w.app.sections.animate.in_hand(motion(&w));
    let mut now = was.clone();
    now.bone_euler_deg.insert("M_head".into(), [20.0, 0.0, 0.0]);
    let id = w.app.sections.animate.open;
    w.app.session.project.animation_mut(id).unwrap().set_key(50, Pose { turns: now.bone_euler_deg.into_iter().collect(), ..Pose::default() });
    w.frames(3);
    assert_eq!(motion(&w).keys.len(), 3);
    // Copy there, paste mirrored or not somewhere else.
    w.event(egui::Event::Copy);
    let p = at(&mut w, 10);
    w.click(p);
    w.event(egui::Event::Paste("anything".into()));
    assert_eq!(motion(&w).keys[1].pose.turns["M_head"], [20.0, 0.0, 0.0]);
    w.press(egui::Key::Delete, Modifiers::NONE);
    assert_eq!(motion(&w).keys.len(), 3);
    // It plays and stops, and the end can be dragged.
    w.press(egui::Key::Home, Modifiers::NONE);
    w.press(egui::Key::Space, Modifiers::NONE);
    w.wait(12);
    assert!(w.app.sections.animate.running.is_some_and(|f| f > 1.0));
    w.press(egui::Key::Space, Modifiers::NONE);
    assert!(w.app.sections.animate.running.is_none());
    let e = w.find("End of the animation").unwrap();
    let frames = motion(&w).frames;
    let px = w.app.sections.animate.line.px();
    w.drag(e, pos2(e.x - 5.0 * px, e.y));
    assert_eq!(motion(&w).frames, frames - 5);
}

/// The ring of a joint in the picture turns it and the pose is kept.
#[test]
fn the_picture_turns_joints() {
    let Some(mut w) = started("animate-view", SIZES[1].1) else { return };
    w.app.sections.animate.at = 20;
    w.frames(6);
    let before = motion(&w).keys.len();
    // Somewhere on a ring around the shoulder; the rings are found by trying.
    let mid = pos2(800.0, 360.0);
    for i in 0..400 {
        let a = i as f32 * 2.4;
        let p = mid + egui::vec2(a.cos(), a.sin()) * (i as f32).sqrt() * 11.0;
        w.drag(p, p + egui::vec2(30.0, 18.0));
        if motion(&w).keys.len() > before {
            break;
        }
    }
    let m = motion(&w);
    assert_eq!(m.keys.len(), before + 1, "no joint could be turned");
    assert_eq!(m.keys[1].frame, 20);
    assert!(!m.keys[1].pose.is_empty());
}

#[test]
fn an_animation_is_an_emote_everywhere() {
    let Some(mut w) = started("animate-use", SIZES[1].1) else { return };
    wave(&mut w);
    let id = w.app.sections.animate.open;
    let clips = own_play(id);
    w.hit("Give it to the kid");
    w.frames(3);
    assert_eq!(w.app.session.project.kid().unwrap().play.clips, clips);
    assert!(w.app.session.project.film.is_empty());
    w.hit("Put it in the film");
    w.settle();
    assert!(w.app.section == Section::Film);
    let film = &w.app.session.project.film;
    assert_eq!(film.shots.len(), 1);
    let act = &film.shots[0].roles[0].acts[0];
    assert_eq!((act.clips.clone(), act.label.as_str()), (clips.clone(), "Wave to a friend"));
    assert!(film.shots[0].secs >= 2.0);
    assert_eq!(w.app.session.project.uses_of(id), 2);
    // The film shows it: the kid is not the same at its start and with the arm up.
    w.app.sections.film.show_at(0.0);
    w.frames(20);
    let a = w.shot("animate-film-a").2;
    w.app.sections.film.show_at(0.6);
    w.frames(20);
    let b = w.shot("animate-film-b").2;
    assert!(a.iter().zip(&b).filter(|(a, b)| a.abs_diff(**b) > 30).count() > 2000);
    // The project remembers it, also as text.
    let text = serde_json::to_string(&w.app.session.project).unwrap();
    let back: crate::core::Project = serde_json::from_str(&text).unwrap();
    assert_eq!(back.animations, w.app.session.project.animations);
    // Deleting it leaves the film working, and undo brings it back.
    w.app.session.project.animations.clear();
    w.frames(6);
    assert!(w.app.lib.clip(&clips[0]).is_none());
    w.press(egui::Key::Z, Modifiers::COMMAND);
    w.frames(3);
    assert!(w.app.lib.clip(&clips[0]).is_some());
}

#[test]
fn files_go_out_and_come_back() {
    let Some(mut w) = started("animate-files", SIZES[1].1) else { return };
    wave(&mut w);
    let own = motion(&w).clone();
    for (format, name) in [(Format::Own, "wave.toyanim"), (Format::Glb, "wave.glb"), (Format::Bvh, "wave.bvh")] {
        let to = folder().join(name);
        let _ = std::fs::remove_file(&to);
        w.app.sections.animate.show_animation(own.id);
        w.app.sections.animate.files.format = format;
        w.app.sections.animate.files.target = Some(to.clone());
        w.frames(2);
        w.settle();
        assert!(to.metadata().is_ok_and(|m| m.len() > 500), "{name} was not written");
        let before = w.app.session.project.animations.len();
        w.app.sections.animate.files.dropped(to);
        w.frames(2);
        w.settle();
        assert_eq!(w.app.session.project.animations.len(), before + 1, "{name}");
        let back = motion(&w).clone();
        assert_ne!(back.id, own.id, "what came in is open");
        assert_eq!(back.frames, own.frames, "{name}");
        if format == Format::Own {
            assert_eq!(back.keys, own.keys);
        }
        // The kid does the same, whichever way it went.
        let hands = [own.id, back.id].map(|id| w.app.stage.moved_bones(&mut w.app.lib, &own_play(id), own.frames + 1, RATE).unwrap());
        for bone in ["R_hand", "M_head", "L_foot"] {
            let mut worst = 0.0f32;
            let i = hands[0].0.index(bone).unwrap();
            for (a, b) in hands[0].1.iter().zip(&hands[1].1) {
                worst = worst.max(a[i].w_axis.distance(b[i].w_axis));
            }
            println!("{name}: {bone} is at most {worst} away");
            // A kid is 15 tall. The game's clips also stretch bones a little, which the other
            // formats leave out.
            assert!(worst < 0.4, "{name}: {bone} {worst}");
        }
        w.frames(10);
        w.shot(&format!("animate-back-{}", name.replace('.', "-")));
    }
}
