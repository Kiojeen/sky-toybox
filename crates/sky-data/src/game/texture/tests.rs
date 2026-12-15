use super::*;
use crate::game::texture::catalog::TextureCatalog;
use std::collections::BTreeMap;

/// A KTX 1.1 file: `layers` 0 means "not an array"; `surfaces[mip]` is each mip's image data.
fn ktx(gl: u32, w: u32, h: u32, layers: u32, faces: u32, mips: &[Vec<u8>], kv: &[(&str, &str)]) -> Vec<u8> {
    let mut kv_block = Vec::new();
    for (k, v) in kv {
        let entry = format!("{k}\0{v}\0");
        kv_block.extend_from_slice(&(entry.len() as u32).to_le_bytes());
        kv_block.extend_from_slice(entry.as_bytes());
        kv_block.resize(kv_block.len().div_ceil(4) * 4, 0);
    }
    let mut b = vec![0u8; 64];
    b[..12].copy_from_slice(&MAGIC);
    b[12..16].copy_from_slice(&0x0403_0201u32.to_le_bytes());
    b[28..32].copy_from_slice(&gl.to_le_bytes());
    b[36..40].copy_from_slice(&w.to_le_bytes());
    b[40..44].copy_from_slice(&h.to_le_bytes());
    b[48..52].copy_from_slice(&layers.to_le_bytes());
    b[52..56].copy_from_slice(&faces.to_le_bytes());
    b[56..60].copy_from_slice(&(mips.len() as u32).to_le_bytes());
    b[60..64].copy_from_slice(&(kv_block.len() as u32).to_le_bytes());
    b.extend_from_slice(&kv_block);
    for m in mips {
        b.extend_from_slice(&(m.len() as u32).to_le_bytes());
        b.extend_from_slice(m);
        b.resize(b.len().div_ceil(4) * 4, 0);
    }
    b
}

#[test]
fn rgba_mips_and_key_values() {
    let mip0: Vec<u8> = (0..16u8).flat_map(|i| [i, 1, 2, 3]).collect();
    let mip1 = vec![9u8; 4];
    let bytes = ktx(0x8C43, 2, 2, 0, 1, &[mip0, mip1], &[("KramChannels", "Alb.ra,Alb.ga,Alb.ba,Alb.a"), ("X", "")]);
    let t = Texture::parse(bytes).unwrap();
    assert_eq!(t.mips.len(), 2);
    assert!(t.header.srgb && t.header.premultiplied());
    assert_eq!(t.header.value("X"), Some(""));
    assert_eq!(t.header.format_label(), "RGBA8 sRGB");
    assert_eq!(t.header.gl_internal_name(), "GL_SRGB8_ALPHA8");
    assert_eq!(t.header.full_mip_count(), 2);
    let all = t.decode_all().unwrap();
    assert_eq!(all.len(), 2);
    assert_eq!(all[1][0].width, 1);
    assert_eq!(all[1][0].to_rgba8(), vec![9; 4]);
    assert_eq!(t.header.memory_bytes(), 16 + 4);
    assert!(t.decode(2, 0).is_err());
    assert!(t.decode(0, 1).is_err());
}

#[test]
fn array_layers_and_cube_faces() {
    // 4x4 BC4 array with 3 layers: each mip's imageSize covers all layers.
    let mips = vec![vec![1u8; 8 * 3], vec![2u8; 8 * 3], vec![3u8; 8 * 3]];
    let t = Texture::parse(ktx(0x8DBB, 4, 4, 3, 1, &mips, &[])).unwrap();
    assert_eq!(t.surface_count(), 3);
    assert_eq!(t.mips.len(), 3);
    assert_eq!(t.surface_label(2), "Layer 2");
    for m in 0..3 {
        for s in 0..3 {
            let img = t.decode(m, s).unwrap();
            assert!(!img.is_float());
        }
    }
    // A non-array cube map: imageSize is one face.
    let face = vec![0x40u8; 2 * 2 * 4];
    let mut bytes = ktx(0x8058, 2, 2, 0, 6, &[], &[]);
    bytes[56..60].copy_from_slice(&1u32.to_le_bytes());
    bytes.extend_from_slice(&(face.len() as u32).to_le_bytes());
    for _ in 0..6 {
        bytes.extend_from_slice(&face);
    }
    let cube = Texture::parse(bytes).unwrap();
    assert!(cube.header.is_cube());
    assert_eq!(cube.surface_count(), 6);
    assert_eq!(cube.surface_label(3), "Face -Y");
    assert_eq!(cube.decode(0, 5).unwrap().to_rgba8()[0], 0x40);
}

#[test]
fn float_and_two_channel_formats() {
    let h = |v: f32| half::f16::from_f32(v).to_bits().to_le_bytes();
    let mut px = Vec::new();
    for v in [0.25f32, 2.0, -1.0, 1.0] {
        px.extend_from_slice(&h(v));
    }
    let t = Texture::parse(ktx(0x881A, 1, 1, 0, 1, &[px], &[])).unwrap();
    let img = t.decode(0, 0).unwrap();
    assert!(img.is_float());
    assert_eq!(img.pixel(0, 0), Some([0.25, 2.0, -1.0, 1.0]));
    assert_eq!(img.to_rgba16()[1], 65535);

    let r32: Vec<u8> = 0.5f32.to_le_bytes().to_vec();
    let t = Texture::parse(ktx(0x822E, 1, 1, 0, 1, &[r32], &[])).unwrap();
    assert_eq!(t.decode(0, 0).unwrap().pixel(0, 0), Some([0.5, 0.0, 0.0, 1.0]));

    let rg = Texture::parse(ktx(0x822B, 1, 1, 0, 1, &[vec![10, 20]], &[])).unwrap();
    assert_eq!(rg.decode(0, 0).unwrap().to_rgba8(), vec![10, 20, 0, 255]);

    // BC5 snorm decodes to floats.
    let bc5s = Texture::parse(ktx(0x8DBE, 4, 4, 0, 1, &[vec![0u8; 16]], &[])).unwrap();
    let img = bc5s.decode(0, 0).unwrap();
    assert!(img.is_float());
    assert_eq!(img.to_rgba8_signed().len(), 64);
    // BC6H decodes.
    let bc6 = Texture::parse(ktx(0x8E8F, 4, 4, 0, 1, &[vec![0u8; 16]], &[])).unwrap();
    assert!(bc6.decode(0, 0).unwrap().is_float());
}

#[test]
fn every_format_has_consistent_info() {
    for f in Format::ALL {
        let i = f.info();
        assert!(i.block_bytes.is_some() != i.pixel_bytes.is_some(), "{f:?}");
        assert!(f.surface_size(4, 4) > 0);
        assert!(f.gl_name(false).starts_with("GL_"));
        assert!((1..=4).contains(&i.channels));
    }
    assert_eq!(Format::from_gl(0x8E8D), Some((Format::Bc7, true)));
    assert_eq!(Format::from_gl(0x1234), None);
}

#[test]
fn corrupt_files_never_panic() {
    let full = ktx(0x8E8C, 8, 8, 2, 1, &[vec![7u8; 64 * 2], vec![7u8; 16 * 2], vec![7u8; 16 * 2]], &[("K", "V")]);
    for len in 0..full.len() {
        if let Ok(t) = Texture::parse(full[..len].to_vec()) {
            let _ = t.decode_all();
        }
        let _ = Header::parse(&full[..len]);
    }
    for i in 0..full.len() {
        for bit in [0x01u8, 0x80, 0xff] {
            let mut bad = full.clone();
            bad[i] ^= bit;
            if let Ok(t) = Texture::parse(bad) {
                for m in 0..t.mips.len() {
                    for s in 0..t.surface_count() {
                        let _ = t.decode(m, s);
                    }
                }
            }
        }
    }
    assert!(Texture::parse(vec![0; 10]).is_err());
    // Absurd sizes with no payload are rejected before allocating.
    let mut huge = ktx(0x8058, 16384, 16384, 4000, 1, &[vec![0; 4]], &[]);
    assert!(Texture::parse(huge.clone()).is_err());
    huge[48..52].copy_from_slice(&0u32.to_le_bytes());
    assert!(Texture::parse(huge).is_err());
    assert!(decode_surface(Format::Rgba8, 4, 4, &[0; 3]).is_err());
}

#[test]
fn surface_labels() {
    let mut h = Header::parse(&ktx(0x8058, 1, 1, 0, 1, &[vec![0; 4]], &[])).unwrap();
    assert_eq!(surface_label(&h, 0), "Surface 0");
    h.layers = 2;
    h.faces = 6;
    assert_eq!(surface_label(&h, 7), "Layer 1 · Face -X");
}

/// Decodes every texture of the local install: every mip, every surface. Prints
/// counts per format. Skipped when no install is found (set `SKY_PATH`).
#[test]
fn decodes_every_texture_of_the_install() {
    let Some(root) = crate::game::install::find_install(None) else {
        eprintln!("no Sky install found, skipping");
        return;
    };
    let cat = TextureCatalog::open(&root).expect("catalog");
    assert!(cat.entries.len() > 100, "only {} textures", cat.entries.len());
    let mut per_format: BTreeMap<String, (usize, usize, usize)> = BTreeMap::new();
    let mut failures = Vec::new();
    let (mut surfaces, mut mips) = (0usize, 0usize);
    for e in &cat.entries {
        let t = match Texture::load(&e.path) {
            Ok(t) => t,
            Err(err) => {
                failures.push(format!("{}: {err:#}", e.stem));
                continue;
            }
        };
        let row = per_format.entry(t.header.format_label()).or_default();
        row.0 += 1;
        for m in 0..t.mips.len() {
            mips += 1;
            row.1 += 1;
            for s in 0..t.mips[m].surface_count() {
                match t.decode(m, s) {
                    Ok(img) => {
                        assert_eq!(img.to_rgba8().len(), t.mips[m].width as usize * t.mips[m].height as usize * 4);
                        surfaces += 1;
                        row.2 += 1;
                    }
                    Err(err) => failures.push(format!("{} mip {m} surface {s}: {err:#}", e.stem)),
                }
            }
        }
        if t.mips.len() < t.header.mip_count.min(MAX_MIPS) as usize {
            failures.push(format!("{}: {} of {} mips stored", e.stem, t.mips.len(), t.header.mip_count));
        }
    }
    eprintln!("decoded {} textures, {mips} mips, {surfaces} surfaces", cat.entries.len());
    for (f, (files, m, s)) in &per_format {
        eprintln!("  {f:<12} {files:>4} files {m:>5} mips {s:>5} surfaces");
    }
    assert!(failures.is_empty(), "{} failures:\n{}", failures.len(), failures.join("\n"));

    // Sprites: every region's atlas resolves to a file and crops inside it.
    let mut per_group: BTreeMap<&str, usize> = BTreeMap::new();
    let mut unresolved = Vec::new();
    for r in &cat.regions {
        match cat.atlas_of(r) {
            Some(i) => {
                let e = &cat.entries[i];
                let pr = r.pixel_rect(e.width(), e.height());
                assert!(pr.x + pr.w <= e.width() && pr.y + pr.h <= e.height(), "{}", r.name);
                *per_group.entry(r.group.as_str()).or_default() += 1;
            }
            None => unresolved.push(format!("{} -> {}", r.name, r.image)),
        }
    }
    eprintln!("atlas sprites: {} ({} unresolved)", cat.regions.len(), unresolved.len());
    for (g, n) in &per_group {
        eprintln!("  {g:<16} {n}");
    }
    assert!(per_group.get("UIPackedAtlas").copied().unwrap_or(0) > 1000);
    let with_names = cat.entries.iter().filter(|e| !e.names.is_empty()).count();
    eprintln!("textures with ImageDefs names: {with_names}");
    let mut cats: BTreeMap<&str, usize> = BTreeMap::new();
    for e in &cat.entries {
        *cats.entry(e.category.label()).or_default() += 1;
    }
    eprintln!("categories: {cats:?}");
    let outfit_used = cat.entries.iter().filter(|e| !cat.usage_of(e).is_empty()).count();
    eprintln!("textures with outfit usage: {outfit_used}");
    // One real sprite crops and one name resolves both ways.
    let (heart, atlas) = cat.sprite("UiMiscHeart").expect("UiMiscHeart sprite");
    let atlas = &cat.entries[atlas.expect("atlas file")];
    let img = Texture::load(&atlas.path).unwrap().decode(0, 0).unwrap();
    let (w, h, px) = heart.crop(&img.to_rgba8(), img.width, img.height);
    assert!(w > 8 && h > 8 && px.len() == (w * h * 4) as usize);
}

