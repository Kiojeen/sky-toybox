//! What the Film section shows and what an export writes are the same pictures.

use super::capture::Picture;
use super::tests::{Bench, bench};
use crate::core::Example;
use film::FocusOn;

const SIZE: [u32; 2] = [640, 360];

/// Waits for the levels the film shows at `t`.
fn ready(b: &mut Bench, t: f32) {
    let film = b.project.film.clone();
    let start = std::time::Instant::now();
    while !b.stage.film_ready(&b.gpu, &mut b.lib, &mut b.project, &film, t, &b.ctx, &mut b.jobs) {
        assert!(start.elapsed().as_secs() < 180, "a level does not load");
        std::thread::sleep(std::time::Duration::from_millis(5));
    }
}

/// The frame at `t` as the Film section's picture has it after the playhead was put there, once
/// it stood there `frames` frames.
fn preview(b: &mut Bench, t: f32, frames: usize) -> Vec<u8> {
    let film = b.project.film.clone();
    b.stage.film_replay(&b.gpu, &mut b.lib, &b.project, &film, t);
    for _ in 0..frames {
        let layers = b.stage.film_at(&b.gpu, &mut b.lib, &b.project, &film, t, 0.0, None);
        b.stage.film_draw(&b.gpu, &mut b.lib, &b.project, &layers, SIZE, &b.ctx, &mut b.jobs);
    }
    b.stage.render.viewport_picture(&b.gpu.device, &b.gpu.queue).unwrap().rgba
}

/// The frame at `t` as an export writes it: every frame before it moves the wind on.
fn exported(b: &mut Bench, t: f32) -> Vec<u8> {
    let film = b.project.film.clone();
    let fps = film.fps as f32;
    let last = (t * fps).round() as u32;
    b.stage.film_rewind();
    for n in 0..last {
        b.stage.film_at(&b.gpu, &mut b.lib, &b.project, &film, n as f32 / fps, if n == 0 { 0.0 } else { 1.0 / fps }, None);
    }
    let layers = b.stage.film_at(&b.gpu, &mut b.lib, &b.project, &film, t, if last == 0 { 0.0 } else { 1.0 / fps }, None);
    let metered = std::mem::replace(&mut b.stage.render.level.meter_captures, true);
    let px = b.stage.film_picture(&b.gpu, &mut b.lib, &b.project, &layers, Picture::new(SIZE[0], SIZE[1])).unwrap();
    b.stage.render.level.meter_captures = metered;
    px
}

/// Mean and largest difference of the colour channels, 0 to 255, and the share of pixels off by
/// more than 24 in any channel.
fn compare(a: &[u8], b: &[u8]) -> (f64, u8, f64) {
    let (mut sum, mut most, mut far) = (0u64, 0u8, 0usize);
    for (p, q) in a.chunks_exact(4).zip(b.chunks_exact(4)) {
        let d = (0..3).map(|c| p[c].abs_diff(q[c])).max().unwrap_or(0);
        sum += (0..3).map(|c| u64::from(p[c].abs_diff(q[c]))).sum::<u64>();
        most = most.max(d);
        far += usize::from(d > 24);
    }
    let n = a.len() / 4;
    (sum as f64 / (n * 3) as f64, most, far as f64 / n as f64)
}

fn save(name: &str, px: &[u8]) {
    let dir = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("target/shots/film-match");
    let _ = std::fs::create_dir_all(&dir);
    data::image::write_png(&dir.join(format!("{name}.png")), SIZE[0], SIZE[1], px).unwrap();
}

/// Every shot of the example film: a level in daylight, a lens with a grade, another level
/// after a dissolve, and a painted look. What differs is only how edges are smoothed: the view
/// over time, the file by drawing larger.
#[test]
fn the_preview_and_the_export_draw_the_same_frames() {
    let Some(mut b) = bench("film match") else { return };
    b.project = crate::sections::film::example::open(Example::Travellers, &b.lib);
    for t in [2.0, 6.5, 11.0, 16.5] {
        ready(&mut b, t);
        let shown = preview(&mut b, t, 24);
        let written = exported(&mut b, t);
        let (mean, most, far) = compare(&shown, &written);
        eprintln!("{t} s: mean {mean:.2}, most {most}, far {:.2}%", far * 100.0);
        save(&format!("{t}-preview"), &shown);
        save(&format!("{t}-export"), &written);
        assert!(mean < 4.0 && far < 0.04, "at {t} s the file differs from the view: mean {mean:.2}, {:.2}% far off", far * 100.0);
    }
}

/// Detail in `px` over the pixels `inside` picks: the mean size of the brightness Laplacian.
fn detail(px: &[u8], inside: &[bool]) -> f64 {
    let [w, h] = SIZE.map(|v| v as usize);
    let luma = |x: usize, y: usize| {
        let i = (y * w + x) * 4;
        0.2126 * f64::from(px[i]) + 0.7152 * f64::from(px[i + 1]) + 0.0722 * f64::from(px[i + 2])
    };
    let (mut sum, mut n) = (0.0, 0usize);
    for y in 1..h - 1 {
        for x in 1..w - 1 {
            if inside[y * w + x] {
                sum += (4.0 * luma(x, y) - luma(x - 1, y) - luma(x + 1, y) - luma(x, y - 1) - luma(x, y + 1)).abs();
                n += 1;
            }
        }
    }
    sum / n.max(1) as f64
}

/// `mask` grown (`by` > 0) or shrunk (`by` < 0) by that many pixels.
fn grow(mask: &[bool], by: i32) -> Vec<bool> {
    let [w, h] = SIZE.map(|v| v as i32);
    let want = by > 0;
    (0..w * h)
        .map(|i| {
            let (x, y) = (i % w, i / w);
            let r = by.abs();
            let any = (-r..=r).flat_map(|dy| (-r..=r).map(move |dx| (dx, dy))).any(|(dx, dy)| {
                let (u, v) = (x + dx, y + dy);
                let on = (0..w).contains(&u) && (0..h).contains(&v) && mask[(v * w + u) as usize];
                on == want
            });
            if want { any } else { !any }
        })
        .collect()
}

/// A film frame drawn as an export draws it, the kids hidden or not.
fn frame(b: &mut Bench, t: f32, kids: bool) -> Vec<u8> {
    let film = b.project.film.clone();
    b.stage.film_rewind();
    let mut layers = b.stage.film_at(&b.gpu, &mut b.lib, &b.project, &film, t, 0.0, None);
    for k in layers.iter_mut().flat_map(|l| &mut l.show.kids) {
        k.visible &= kids;
    }
    b.stage.film_picture(&b.gpu, &mut b.lib, &b.project, &layers, Picture::new(SIZE[0], SIZE[1])).unwrap()
}

#[test]
fn the_lens_blurs_the_background_and_keeps_the_kid_sharp() {
    let Some(mut b) = bench("film focus") else { return };
    b.project = crate::sections::film::example::open(Example::Travellers, &b.lib);
    // Wren walks in from far away while the camera waits by Moth, with every kid kept sharp;
    // then Moth looks up, the kid in view.
    for (t, shot, on) in [(1.2, 0, FocusOn::Everyone), (6.5, 1, FocusOn::InView)] {
        ready(&mut b, t);
        b.project.film.shots[shot].camera.focus_on = on;
        let stops = |b: &mut Bench, f_stop| {
            for k in &mut b.project.film.shots[shot].camera.keys {
                (k.pose.f_stop, k.pose.focus, k.pose.focal_mm) = (f_stop, 0.0, 70.0);
            }
        };
        stops(&mut b, 0.0);
        let sharp = frame(&mut b, t, true);
        let empty = frame(&mut b, t, false);
        stops(&mut b, 1.4);
        // As films were focused before: on the point the camera aims at, at that depth alone.
        let aim = b.project.film.shots[shot].camera.keys[0].pose.focus_distance();
        for k in &mut b.project.film.shots[shot].camera.keys {
            k.pose.focus = aim;
        }
        let aimed = frame(&mut b, t, true);
        stops(&mut b, 1.4);
        let soft = frame(&mut b, t, true);
        save(&format!("focus-{t}-off"), &sharp);
        save(&format!("focus-{t}-aimed"), &aimed);
        save(&format!("focus-{t}-on"), &soft);
        // The kids are where hiding them changes the picture.
        let kid: Vec<bool> = sharp.chunks_exact(4).zip(empty.chunks_exact(4)).map(|(a, e)| (0..3).any(|c| a[c].abs_diff(e[c]) > 30)).collect();
        let around = grow(&kid, 14);
        let (inner, rest) = (grow(&kid, -2), around.iter().map(|a| !a).collect::<Vec<_>>());
        let (kid_before, kid_after) = (detail(&sharp, &inner), detail(&soft, &inner));
        let (bg_before, bg_after) = (detail(&sharp, &rest), detail(&soft, &rest));
        let (kid_aimed, bg_aimed) = (detail(&aimed, &inner), detail(&aimed, &rest));
        eprintln!("{t} s: kids {kid_before:.2}, focused on the aim {kid_aimed:.2}, on the kids {kid_after:.2}; background {bg_before:.2}, {bg_aimed:.2}, {bg_after:.2}");
        assert!(inner.iter().filter(|k| **k).count() > 2000, "a kid is in the picture");
        assert!(kid_after > kid_before * 0.9, "the kids blur: {kid_before:.2} -> {kid_after:.2}");
        // Every kid sharp leaves less to blur behind them than one.
        let most = if on == FocusOn::Everyone { 0.8 } else { 0.6 };
        assert!(bg_after < bg_before * most, "the background stays sharp: {bg_before:.2} -> {bg_after:.2}");
    }
}
