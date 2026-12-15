//! Makes printable figures from a real install and writes them where they can be looked at.
//!
//! `cargo run --profile quick -p sky-print --example print_check -- [item names] [key=value …]`
//!
//! Keys: `out` (default `target/print_check/figure`), `detail`, `stand`, `text`, `place`, `style`,
//! `font`, `clip`, `time`, `held=1`, `height`, `wall`, `split` (`neck,waist` or heights),
//! `hollow` (wall), `palette`, `post` (lift in mm), `seed`, `dia`, `step`, `bevel`, `list=1` (item names).
//! Open the result in Blender with `tests/print_check.py`.

#[path = "../tests/support/mod.rs"]
mod support;

use sky_print::*;
use std::time::Instant;

fn main() -> anyhow::Result<()> {
    let args: Vec<String> = std::env::args().skip(1).collect();
    let get = |k: &str| args.iter().find_map(|a| a.strip_prefix(k)?.strip_prefix('='));
    let num = |k: &str| get(k).and_then(|v| v.parse::<f32>().ok());
    if get("list").is_some() {
        if let Some(root) = sky_data::testing::sky_root("print_check") {
            for it in &sky_data::kid::catalog::AssetCatalog::load(&root)?.items {
                println!("{:?} {}", it.slot, it.name);
            }
        }
        return Ok(());
    }
    let items: Vec<&str> = args.iter().filter(|a| !a.contains('=')).map(|a| a.as_str()).collect();
    let kid = support::Kid { items: &items, clip: get("clip").unwrap_or(""), time: num("time").unwrap_or(1.3), prop_in_hand: get("held").is_some() };
    let Some(scene) = support::kid_scene("print_check", kid) else { return Ok(()) };

    let mut s = PrintSettings::default();
    let named = |k: &str| get(k).map(|v| serde_json::Value::String(v.to_string()));
    if let Some(v) = named("detail") {
        s.detail = serde_json::from_value(v)?;
    }
    if let Some(v) = named("stand") {
        s.stand.shape = serde_json::from_value(v)?;
    }
    if let Some(v) = named("place") {
        s.text.place = serde_json::from_value(v)?;
    }
    if let Some(v) = named("style") {
        s.text.style = serde_json::from_value(v)?;
    }
    s.text.text = get("text").unwrap_or("").to_string();
    if let Some(f) = get("font") {
        s.text.font = Font(Some(std::fs::read(f)?.into()));
    }
    s.height = num("height").unwrap_or(s.height);
    s.min_wall = num("wall").unwrap_or(s.min_wall);
    s.stand.seed = num("seed").map(|v| v as u32).unwrap_or(s.stand.seed);
    s.stand.diameter = num("dia");
    s.stand.step = num("step").unwrap_or(s.stand.step);
    s.stand.bevel = num("bevel").unwrap_or(s.stand.bevel);
    s.palette = num("palette").map(|v| v as u32);
    if get("post").is_some() {
        s.post.mode = PostMode::On;
        s.post.lift = num("post").unwrap_or(0.0);
    }
    if let Some(w) = num("hollow") {
        s.hollow = HollowSettings { enabled: true, wall: w, ..s.hollow };
    }
    if let Some(v) = get("split") {
        s.split.enabled = true;
        s.split.cuts = v
            .split(',')
            .map(|c| match c {
                "neck" => CutAt::Neck,
                "waist" => CutAt::Waist,
                z => CutAt::Height(z.parse().unwrap_or(50.0)),
            })
            .collect();
    }

    let progress = sky_data::game::Progress::default();
    let mut printer = Printer::default();
    let t = Instant::now();
    let f = printer.build(&scene, &s, &progress)?;
    println!("built in {:.2?}: {:?}", t.elapsed(), f.timings);
    let t = Instant::now();
    printer.build(&scene, &PrintSettings { stand: StandSettings { height: 9.0, ..s.stand.clone() }, ..s.clone() }, &progress)?;
    println!("another stand in {:.2?}", t.elapsed());
    for n in &f.notes {
        println!("note: {n}");
    }
    let t = Instant::now();
    let r = check(&f, &CheckSettings::default(), &progress)?;
    println!("checked in {:.2?}; watertight {}", t.elapsed(), r.watertight());
    println!("stand {:.1} mm, contact {:.1} mm²", f.stand_diameter, f.contact_mm2);
    println!("balance: margin {:.1} mm, falls at {:.1}°; {:?}", r.balance.margin_mm, r.balance.tip_angle_deg, r.material);
    for p in &r.pieces {
        println!(
            "{}: {:?}\n  size {:.1} overhang {:.0} of {:.0} mm², thin {:.2}% (least {:.2} mm), islands {}",
            p.name, p.topology, p.size, p.overhang_area_mm2, p.area_mm2, p.thin_share * 100.0, p.thinnest_mm, p.islands.len()
        );
        for i in p.islands.iter().take(6) {
            println!("    island at {:.1} of {:.1} mm²", i.at, i.area_mm2);
        }
    }
    println!("fits: {:?}", r.beds.iter().filter(|b| b.one_plate).map(|b| BEDS[b.bed].name).collect::<Vec<_>>());
    if let Some(p) = &f.palette {
        println!("palette {:?} {:?}", p.colors, p.shares);
    }
    let out = std::path::PathBuf::from(get("out").unwrap_or("target/print_check/figure"));
    if let Some(dir) = out.parent() {
        std::fs::create_dir_all(dir)?;
    }
    for format in Format::ALL {
        let t = Instant::now();
        for file in write(&f, &out, &ExportSettings { format, ..Default::default() })? {
            println!("{} ({} kB) in {:.2?}", file.display(), std::fs::metadata(&file)?.len() / 1024, t.elapsed());
        }
    }
    if let Ok(status) = std::fs::read_to_string("/proc/self/status")
        && let Some(line) = status.lines().find(|l| l.starts_with("VmHWM"))
    {
        println!("{line}");
    }
    Ok(())
}
