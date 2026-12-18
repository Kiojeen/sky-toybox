//! How faithfully the solid follows what it was made from, measured on shapes with known answers.
//! No game, no GPU.

use data::game::Progress;
use glam::{Vec3, vec3};
use print::*;

mod support;
use support::measure::{at, vertex_distances};
use support::shapes::*;

fn ball(settings: &PrintSettings) -> Figure {
    solidify(&scene(vec![sphere(10.0)]), settings, &Progress::default()).unwrap()
}

/// The figure without stand or text, moved so that its volume centre is at the origin.
fn centred(f: &Figure) -> TriMesh {
    let mut m = f.assembled.filtered(|t| f.assembled.regions[t] == Region::Figure);
    let c = m.volume_and_centre().1.as_vec3();
    m.positions.iter_mut().for_each(|p| *p -= c);
    m
}

#[test]
fn simplifying_moves_the_surface_by_hundredths_of_a_millimetre() {
    // Left as the grid made it, and as the detail simplifies it.
    let raw = centred(&ball(&PrintSettings { triangles: Some(4_000_000), ..plain(100.0) }));
    let kept = centred(&ball(&plain(100.0)));
    assert!(kept.triangles.len() * 3 < raw.triangles.len(), "{} of {}", kept.triangles.len(), raw.triangles.len());
    let (d, far) = vertex_distances(&kept, &raw);
    let (back, _) = vertex_distances(&raw, &kept);
    assert_eq!(far, 0);
    // A cell is 0.25 mm at draft detail here.
    assert!(at(&d, 0.99) < 0.03 && at(&back, 0.99) < 0.03, "{} {}", at(&d, 0.99), at(&back, 0.99));
    assert!(at(&d, 1.0) < 0.1 && at(&back, 1.0) < 0.1, "{} {}", at(&d, 1.0), at(&back, 1.0));
}

#[test]
fn flat_things_need_few_triangles_and_round_things_more() {
    let mut s = plain(100.0);
    s.detail = Detail::Normal;
    let slab = solidify(&scene(vec![cuboid("Slab", Vec3::ZERO, vec3(60.0, 100.0, 30.0), false)]), &s, &Progress::default()).unwrap();
    let round = ball(&s);
    let (a, b) = (slab.assembled.triangles.len(), round.assembled.triangles.len());
    // A grid of 147 µm gives millions of triangles on a ball; a slab has twelve corners to keep.
    assert!(a < 2_000, "{a}");
    assert!(b > a * 20 && b < Detail::Normal.triangle_budget(), "{a} {b}");
    close_volume(&slab, 60.0 * 100.0 * 30.0 * (100.0f32 / 100.0).powi(3));
}

fn close_volume(f: &Figure, expect: f32) {
    let v = f.assembled.volume_and_centre().0 as f32;
    assert!((v / expect - 1.0).abs() < 0.01, "{v} against {expect}");
}

#[test]
fn a_number_of_triangles_asked_for_is_kept() {
    for n in [20_000usize, 60_000] {
        let f = ball(&PrintSettings { triangles: Some(n), ..plain(100.0) });
        let got = f.assembled.triangles.len();
        assert!((got as f32 / n as f32 - 1.0).abs() < 0.1, "{got} for {n}");
    }
}

#[test]
fn the_grid_gets_finer_with_every_detail() {
    let cells: Vec<f32> = Detail::ALL.iter().map(|d| d.cell_mm(100.0)).collect();
    assert!(cells.windows(2).all(|w| w[1] < w[0]), "{cells:?}");
    // Normal resolves a one millimetre wall with at least six cells.
    assert!(Detail::Normal.cell_mm(100.0) <= 1.0 / 6.0, "{cells:?}");
    let caps: Vec<usize> = Detail::ALL.iter().map(|d| d.triangle_budget()).collect();
    assert!(caps.windows(2).all(|w| w[1] > w[0]));
    assert_eq!(PrintSettings::default().detail, Detail::Normal);
}
