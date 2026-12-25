//! A count of how every level's objects are dressed: which shaders, which uniforms the reader
//! keeps or drops, and what the textures they name are. Run by hand
//! (`cargo test -p data audit -- --ignored --nocapture`); the numbers go in `docs/lighting.md`.

use std::collections::{BTreeMap, HashMap};

use super::install::GameInstall;
use super::ktx;
use super::level::{Level, ShaderFamily};
use super::tgcl::{self, FieldsExt};

#[derive(Default)]
struct Tally(BTreeMap<String, usize>);

impl Tally {
    fn add(&mut self, k: impl Into<String>) {
        *self.0.entry(k.into()).or_default() += 1;
    }
    fn print(&self, title: &str, most: usize) {
        let mut v: Vec<_> = self.0.iter().collect();
        v.sort_by(|a, b| b.1.cmp(a.1).then(a.0.cmp(b.0)));
        eprintln!("== {title} ({} kinds, {} in all)", v.len(), v.iter().map(|x| x.1).sum::<usize>());
        for (k, n) in v.into_iter().take(most) {
            eprintln!("{n:>7}  {k}");
        }
    }
}

#[test]
#[ignore = "reads every level of the game"]
fn audit() {
    let Some(root) = crate::testing::game_root("audit") else { return };
    let install = GameInstall::open(&root).expect("install opens");
    let mut shaders = Tally::default();
    let mut uniforms = Tally::default();
    let mut slots = Tally::default();
    let mut formats = Tally::default();
    let mut missing = Tally::default();
    let mut looks = Tally::default();
    let mut values = Tally::default();
    let mut by_level = Tally::default();
    let mut turned_in = Tally::default();
    let mut scripted = Tally::default();
    let mut ktx_of: HashMap<String, Option<(ktx::Codec, bool)>> = HashMap::new();
    assert!(!install.shaders.is_empty(), "ShaderDefs.lua is read");
    for info in &install.levels {
        let data = crate::files::read(info.objects_path()).expect("reads");
        let objects = tgcl::parse(&data).expect("parses");
        let mut level = Level::from_objects(info.clone(), &objects);
        level.apply_shaders(&install.shaders);
        let dump = std::env::var("TOYBOX_DUMP").is_ok_and(|d| d == info.id);
        for o in level.objects.iter().filter(|o| o.family != ShaderFamily::Hidden) {
            shaders.add(format!("{:?} {}", o.family, o.shader));
            if dump && o.params.defines.is_some_and(|d| d.dazzle) {
                let p = &o.params;
                eprintln!("{} {} on={} amount={} cham_tex={:?} noise={:?} cham_colour={} gain={} tex={:?}", o.mesh, o.shader, o.enabled, p.cham_amount, p.cham_tex, p.noise, p.cham_colour, p.cham_gain, p.diffuse1);
            } else if dump && o.params.defines.is_some_and(|d| d.self_lit || d.colour) {
                let p = &o.params;
                eprintln!("{} {} on={} self_lit={:?} intensity={} adapt={} colour={:?} glow={:?} tex={:?}", o.mesh, o.shader, o.enabled, p.self_lit, p.glow_intensity, p.glow_adapt, p.diffuse_color, p.glow_colour, p.diffuse1);
            }
            let p = &o.params;
            let Some(d) = p.defines else {
                looks.add(format!("shader not in ShaderDefs: {}", o.shader));
                continue;
            };
            looks.add("objects with a known shader");
            let blends = matches!(o.family, ShaderFamily::Translucent | ShaderFamily::Glow);
            let unlit_cutout = o.family == ShaderFamily::Cutout && o.shader.starts_with("Unlit");
            let old_colour = blends || unlit_cutout;
            let coloured = p.diffuse_color.is_some_and(|c| c.truncate().distance(glam::Vec3::ONE) > 0.02);
            if d.colour && coloured && !old_colour && !o.shader.contains("DarkStone") {
                looks.add("u_diffuseColor not white and dropped before");
                by_level.add(info.id.clone());
            }
            if d.colour && !coloured {
                looks.add("u_diffuseColor shader, colour white or absent");
            }
            let see_through = o.shader.starts_with("LitAlpha") || (o.family == ShaderFamily::Glow && o.shader.starts_with("Unlit"));
            if d.self_lit && p.self_lit.x > 0.0 && !see_through {
                looks.add("u_selfLit glow dropped before");
            }
            if d.self_lit && p.glow_adapt > 0.0 {
                looks.add("u_lumGlowAdapt above 0");
            }
            if d.no_uv {
                looks.add("NO_UV: drawn with a texture before");
            }
            if d.dazzle {
                looks.add(if p.cham_amount > 0.0 { "DAZZLECHAM turned at the start" } else { "DAZZLECHAM not turned at the start" });
                if p.cham_amount > 0.0 {
                    turned_in.add(info.id.clone());
                }
            }
            if d.cham {
                looks.add("CHAM shimmer not drawn");
            }
            if matches!(p.diffuse1.as_deref(), Some("Gray" | "GrayD1" | "Black" | "RedL2" | "BlueL2")) && p.color.is_none() {
                looks.add("export tint guessed from the texture name");
            }
        }
        // The raw parameters, with the names the reader does not know.
        let materials: HashMap<u32, &tgcl::Fields> =
            objects.iter().filter(|o| o.class == "LevelMaterial").filter_map(|o| Some((o.fields.u32("bstGuid")?, &o.fields))).collect();
        // What the level's scripts set on meshes, with the value they set.
        for f in objects.iter().filter(|o| o.class == "SetMeshShaderParam").map(|o| &o.fields) {
            let float = |key: &str| match f.get(key) {
                Some(tgcl::Value::Raw(b)) => b.first_chunk::<4>().map(|b| f32::from_le_bytes(*b)),
                _ => None,
            };
            let mut set = |name: &str, v: Option<f32>| scripted.add(format!("{name:<24} {}", v.map_or("?".into(), |v| format!("{v:.2}"))));
            if let Some(n) = f.str("uniformName").filter(|n| !n.is_empty()) {
                set(n, float("valFloat"));
            }
            for i in 2..=8 {
                if f.bool(&format!("setUniform_{i}")) == Some(true) {
                    set(f.str(&format!("uniformName_{i}")).unwrap_or("?"), float(&format!("valFloat_{i}")));
                }
            }
        }
        for obj in &objects {
            let f = &obj.fields;
            let (shader, params) = match obj.class.as_str() {
                "LevelMesh" if f.bool("render") != Some(false) && f.bool("isInvisibleColliderOnly") != Some(true) => {
                    (f.str("shaderName").unwrap_or("Mesh").to_string(), f.array("shaderParams"))
                }
                "Beamo" | "BeamoDecal" => {
                    let Some(m) = f.u32("materialBstGuid").and_then(|g| materials.get(&g)) else { continue };
                    if m.bool("useCustomShader") != Some(true) {
                        continue;
                    }
                    (m.str("shaderName").unwrap_or("Mesh").to_string(), m.array("shaderParams"))
                }
                _ => continue,
            };
            if ShaderFamily::from_shader(&shader) == ShaderFamily::Hidden {
                continue;
            }
            for p in params {
                let Some(name) = p.str("uniformName").or_else(|| p.str("name")) else { continue };
                let tex = p.str("texValue").or_else(|| p.str("tex")).filter(|t| !t.is_empty() && *t != "None");
                uniforms.add(format!("{name:<24} {}", if tex.is_some() { "tex" } else { "vec" }));
                if matches!(name, "u_chamAmount" | "u_emissionScale" | "u_attributeOverrideAmount" | "u_greyOut" | "u_memory" | "u_dissolve") {
                    let v = p.vec4("vecValue").or_else(|| p.vec4("vec")).map_or(f32::NAN, |v| v.x);
                    values.add(format!("{name:<26} {v:.2}"));
                }
                let Some(tex) = tex else { continue };
                slots.add(format!("{name:<20} {shader}"));
                let k = ktx_of.entry(tex.to_string()).or_insert_with(|| {
                    let path = install.image_path(tex)?;
                    let img = ktx::load(path).ok()?;
                    Some((img.codec, img.srgb))
                });
                match k {
                    Some((codec, srgb)) => formats.add(format!("{name:<20} {codec:?} srgb={srgb}")),
                    None if matches!(tex, "White" | "Black" | "UpNormal") => {}
                    None => missing.add(format!("{name:<20} {tex}")),
                }
            }
        }
    }
    looks.print("looks", 100);
    values.print("values", 60);
    by_level.print("levels with the most dropped colours", 30);
    scripted.print("uniforms set by scripts", 40);
    turned_in.print("levels with the most surfaces turned at the start", 20);
    shaders.print("shaders of drawn objects", 400);
    uniforms.print("uniforms", 200);
    slots.print("texture uniforms by shader", 300);
    formats.print("texture formats by uniform", 200);
    missing.print("textures not found", 200);
}
