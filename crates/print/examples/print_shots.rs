//! Pictures and numbers for judging how good a print is: the source mesh of a kid next to the
//! solid made from it, at each detail, flat shaded as a slicer shows it.
//!
//! `cargo run --profile quick -p print --example print_shots -- [item names] [key=value …]`
//!
//! Keys: `out` (default `target/shots/print`), `detail` (`Draft,Normal,Fine`), `height`, `held=1`,
//! `triangles` (a number instead of the detail's own), `size` (pixels of one picture), `wall`, `blend`, `against=1` (what simplifying costs), `view`
//! (`yaw,pitch,x,y,z,span`, the last four as shares of the height, for a close look).
//! Nothing it writes belongs in the repository.

#[path = "../tests/support/mod.rs"]
mod support;

use glam::Vec3;
use print::*;
use support::raster::{Camera, Image, Model, Shading, render};

fn main() -> anyhow::Result<()> {
    let args: Vec<String> = std::env::args().skip(1).collect();
    let get = |k: &str| args.iter().find_map(|a| a.strip_prefix(k)?.strip_prefix('='));
    let num = |k: &str| get(k).and_then(|v| v.parse::<f32>().ok());
    let items: Vec<&str> = args.iter().filter(|a| !a.contains('=')).map(|a| a.as_str()).collect();
    let kid = support::Kid { items: &items, clip: get("clip").unwrap_or(""), time: num("time").unwrap_or(1.3), prop_in_hand: get("held").is_some() };
    let Some(scene) = support::kid_scene("print_shots", kid) else { return Ok(()) };
    let out = std::path::PathBuf::from(get("out").unwrap_or("target/shots/print"));
    let size = num("size").map_or(700, |v| v as u32);
    let details: Vec<Detail> = get("detail")
        .unwrap_or("Draft,Normal,Fine")
        .split(',')
        .filter_map(|d| serde_json::from_value(serde_json::Value::String(d.to_string())).ok())
        .collect();

    let source = source_mesh(&scene, num("height").unwrap_or(100.0));
    println!(
        "source: {} meshes, {} triangles, {} vertices",
        scene.meshes.len(),
        source.1.len(),
        source.0.len()
    );
    // Pictures framed the same way on the figure's own bounds, so a stand does not shift them.
    let views = |(lo, hi): (Vec3, Vec3)| -> Vec<Camera> {
        let height = hi.z - lo.z;
        let mid = (lo + hi) / 2.0;
        if let Some(v) = get("view") {
            // yaw, pitch, and the middle and span as shares of the height.
            let v: Vec<f32> = v.split(',').filter_map(|x| x.parse().ok()).collect();
            if let [yaw, pitch, x, y, z, span] = v[..] {
                let at = Vec3::new(mid.x + x * height, mid.y + y * height, lo.z + z * height);
                return vec![cam(yaw, pitch, at, span * height), cam(yaw + 40.0, pitch, at, span * height)];
            }
        }
        vec![
            cam(0.0, 0.0, mid, height * 1.12),
            cam(90.0, 0.0, mid, height * 1.12),
            cam(35.0, 10.0, mid, height * 1.12),
            cam(20.0, 5.0, Vec3::new(mid.x, mid.y, lo.z + height * 0.86), height * 0.36),
        ]
    };
    let sm = Model { positions: &source.0, triangles: &source.1, colors: &[] };
    let name = if items.is_empty() { "plain".to_string() } else { items.iter().map(|i| i.rsplit('_').next().unwrap_or(i)).collect::<Vec<_>>().join("-") };
    let row = |model: &Model, shading: Shading| Image::row(&views(bounds(model.positions)).iter().map(|c| render(model, c, size, shading)).collect::<Vec<_>>());
    row(&sm, Shading::Smooth).save(&out.join(format!("{name}-source.png")))?;

    for detail in details {
        let mut s = PrintSettings { detail, height: num("height").unwrap_or(100.0), ..Default::default() };
        s.triangles = num("triangles").map(|n| n as usize);
        s.min_wall = num("wall").unwrap_or(s.min_wall);
        s.blend = num("blend").unwrap_or(s.blend);
        let progress = data::game::Progress::default();
        let t = std::time::Instant::now();
        let f = solidify(&scene, &s, &progress)?;
        let took = t.elapsed();
        let m = &f.assembled;
        let by = |r: Region| m.regions.iter().filter(|x| **x == r).count();
        let r = check(&f, &CheckSettings::default(), &progress)?;
        println!(
            "{:?}: {} triangles (figure {}, stand {}, text {}) in {took:.1?}; thinnest {:.2} mm; thin {:.2}%; islands {}",
            detail,
            m.triangles.len(),
            by(Region::Figure),
            by(Region::Stand),
            by(Region::Text),
            r.pieces[0].thinnest_mm,
            r.pieces[0].thin_share * 100.0,
            r.pieces[0].islands.len()
        );
        let body = m.filtered(|t| m.regions[t] == Region::Figure);
        if get("against").is_some() {
            // What simplifying cost: the same figure left as the grid made it.
            let raw = solidify(&scene, &PrintSettings { triangles: Some(4_000_000), ..s.clone() }, &progress)?;
            let raw = raw.assembled.filtered(|t| raw.assembled.regions[t] == Region::Figure);
            // The stand is placed under the balance point, which moves a hair with the mesh: bring
            // the two to the same place before measuring.
            let shift = (raw.volume_and_centre().1 - body.volume_and_centre().1).as_vec3();
            let mut body = body.clone();
            body.positions.iter_mut().for_each(|p| *p += shift);
            let (a, far) = support::measure::vertex_distances(&body, &raw);
            let (b, _) = support::measure::vertex_distances(&raw, &body);
            if get("where").is_some() {
                println!("  shift {shift}");
                let surf = support::measure::Surface::new(&raw, 0.4);
                let mut far: Vec<(f32, Vec3)> = body.positions.iter().filter_map(|p| surf.distance(*p).map(|d| (d, *p))).filter(|x| x.0 > 0.035).collect();
                far.sort_by(|x, y| y.0.total_cmp(&x.0));
                let (lo, hi) = far.iter().fold((Vec3::INFINITY, Vec3::NEG_INFINITY), |(l, h), x| (l.min(x.1), h.max(x.1)));
                println!("  {} vertices over 0.035 mm; boxes {lo} to {hi}; worst {:?}", far.len(), &far[..far.len().min(3)]);
            }
            println!("  quantiles 10/25/50/75/90: {:?}", [0.1, 0.25, 0.5, 0.75, 0.9].map(|q| (support::measure::at(&a, q) * 1000.0).round() / 1000.0));
            let at = support::measure::at;
            println!(
                "  against the grid's own surface ({} triangles): vertices off by p50 {:.4} p99 {:.4} max {:.4} mm ({far} far); the other way p99 {:.4} max {:.4} mm",
                raw.triangles.len(),
                at(&a, 0.5),
                at(&a, 0.99),
                at(&a, 1.0),
                at(&b, 0.99),
                at(&b, 1.0)
            );
        }
        let colors = if get("grey").is_some() { &[][..] } else { &body.colors[..] };
        let model = Model { positions: &body.positions, triangles: &body.triangles, colors };
        let flat = row(&model, Shading::Flat);
        flat.save(&out.join(format!("{name}-{detail:?}-flat.png")))?;
        row(&model, Shading::Smooth).save(&out.join(format!("{name}-{detail:?}-smooth.png")))?;
    }
    Ok(())
}

fn cam(yaw: f32, pitch: f32, target: Vec3, span: f32) -> Camera {
    Camera { yaw, pitch, target, span }
}

fn bounds(p: &[Vec3]) -> (Vec3, Vec3) {
    p.iter().fold((Vec3::INFINITY, Vec3::NEG_INFINITY), |(lo, hi), p| (lo.min(*p), hi.max(*p)))
}

/// Every mesh of the scene in print space, scaled to `height` mm like the print does, as one soup.
fn source_mesh(scene: &exchange::scene::ExportSceneData, height: f32) -> (Vec<Vec3>, Vec<[u32; 3]>) {
    let mut points = Vec::new();
    let mut tris = Vec::new();
    for m in &scene.meshes {
        let base = points.len() as u32;
        points.extend(m.positions.iter().map(|p| Vec3::new(-p[0], p[2], p[1])));
        tris.extend(m.indices.as_chunks::<3>().0.iter().map(|t| t.map(|i| i + base)));
    }
    let (lo, hi) = bounds(&points);
    let scale = height / (hi.z - lo.z);
    let offset = -Vec3::new((lo.x + hi.x) / 2.0, (lo.y + hi.y) / 2.0, lo.z) * scale;
    for p in &mut points {
        *p = *p * scale + offset;
    }
    (points, tris)
}
