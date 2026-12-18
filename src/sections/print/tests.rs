//! The print section as a user meets it: the figure, its checks and the files.

use super::*;
use crate::core::Section;
use crate::dev::{SIZES, Window};
use print::{CutAt, Format, StandShape};

fn open(w: &mut Window) {
    w.settle();
    let kid = w.app.session.project.kid().unwrap().id;
    w.app.actions.push(Action::PrintKid(kid));
    finish(w);
}

/// Frames until the figure is made and checked.
fn finish(w: &mut Window) {
    let start = std::time::Instant::now();
    // The first frames notice what changed.
    w.frames(2);
    while !(w.app.sections.print.press.is_current() && w.app.sections.print.press.made.as_ref().is_some_and(|m| m.checked)) {
        assert!(start.elapsed().as_secs() < 240, "the figure is not done: {:?}", w.app.sections.print.press.error);
        w.frame();
        std::thread::sleep(std::time::Duration::from_millis(4));
    }
    w.settle();
}

#[test]
fn print_at_every_size() {
    for (tag, size) in SIZES {
        let Some(mut w) = Window::open("print", size) else { return };
        open(&mut w);
        assert_eq!(w.app.section, Section::Print);
        w.app.session.project.print.settings.text.text = "Juno".into();
        finish(&mut w);
        w.shot(&format!("print-{tag}"));
        if tag != "m" {
            continue;
        }
        for (name, paint) in [("plain", Paint::Plain), ("overhangs", Paint::Overhangs), ("walls", Paint::Walls)] {
            w.app.sections.print.view.show_paint(paint);
            w.frames(3);
            w.shot(&format!("print-{name}"));
        }
        w.app.sections.print.view.paint = Paint::Colours;
        let whole = w.app.sections.print.view.camera.clone();
        let c = &mut w.app.sections.print.view.camera;
        (c.target.y, c.distance, c.yaw, c.pitch) = (84.0, 60.0, 0.1, 0.05);
        w.frames(3);
        w.shot("print-face");
        w.app.sections.print.view.camera = whole;
        w.app.sections.print.view.balance = true;
        w.tab("Stand");
        let s = &mut w.app.session.project.print.settings;
        s.stand.shape = StandShape::Cloud;
        s.palette = Some(4);
        finish(&mut w);
        w.shot("print-stand");
        w.tab("Figure");
        let s = &mut w.app.session.project.print.settings;
        s.split.enabled = true;
        s.split.cuts = vec![CutAt::Height(45.0)];
        finish(&mut w);
        w.shot("print-cut");
        w.app.sections.print.view.spread = view::Spread::Plate;
        w.frames(4);
        w.shot("print-plate");
    }
}

#[test]
fn figures_are_written_in_every_format() {
    let Some(mut w) = Window::open("print files", SIZES[0].1) else { return };
    open(&mut w);
    let dir = std::path::PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("target/print-test");
    std::fs::create_dir_all(&dir).unwrap();
    for f in Format::ALL {
        let path = dir.join(format!("figure.{}", f.extension()));
        let _ = std::fs::remove_file(&path);
        w.app.prefs.print.format = f;
        w.app.sections.print.export_to(path.clone());
        w.frames(2);
        w.settle();
        assert!(path.metadata().unwrap().len() > 100_000, "{path:?}");
    }
    let m = w.app.sections.print.press.made.as_ref().unwrap();
    assert!(m.report.watertight() && m.report.stands());
    // Undo takes back a setting, and the figure follows.
    w.app.session.project.print.settings.height = 60.0;
    finish(&mut w);
    let tall = |w: &Window| w.app.sections.print.press.made.as_ref().unwrap().figure.assembled.bounds().1.z;
    assert!(tall(&w) < 80.0);
    w.app.actions.push(Action::Undo);
    finish(&mut w);
    assert!(tall(&w) > 100.0, "{}", tall(&w));
}

#[test]
fn the_detail_note_says_what_the_grid_and_the_figure_are() {
    use print::Detail;
    let before = figure::detail_note(Detail::Normal, 100.0, None);
    assert!(before.starts_with("0.15 mm grid"), "{before}");
    assert!(!before.contains("triangles"));
    assert!(figure::detail_note(Detail::Fine, 100.0, Some(259_074)).ends_with("259,074 triangles."));
    // A taller figure gets a coarser grid in millimetres, the same detail in proportion.
    assert!(figure::detail_note(Detail::Normal, 200.0, None).starts_with("0.29 mm grid"));
}
