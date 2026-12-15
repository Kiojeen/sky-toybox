//! The game's shaders as its install has them: what each is called, what its data means, and
//! whether it draws part of the world.
//!
//! Beside every compiled shader lies a `.ref` file that names its inputs, textures and constants.
//! With it a captured draw can be read: which texture is the colour, where the model matrix lies.

use anyhow::{Context, Result, ensure};
use std::collections::HashMap;
use std::path::{Path, PathBuf};

/// What a shader draws.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Role {
    /// Props, creatures, kids, effects: anything placed in the world.
    Object,
    /// The baked ground, clouds and sea, which a level's files hold whole.
    Terrain,
    Cloud,
    Water,
    /// Menus, text, pictures, shadows, and steps of the picture's making. Never looked at.
    Other,
}

impl Role {
    /// By name, and by the pass the game's own list (`ShaderDefs.lua`) puts the shader in.
    fn of(name: &str, group: Option<&str>) -> Self {
        // Text, windows, pictures from the camera or a film, debugging aids.
        const NEVER: &[&str] =
            &["Slug", "ImGui", "Tgui", "Debug", "Hud", "Text", "Video", "Camera", "Tonemap", "Skybox", "SkyDome", "WorldSprite", "Motion", "Prepass", "TrajectoryLine", "NoOp"];
        if NEVER.iter().any(|n| name.contains(n)) || matches!(name, "Sprite" | "SpriteFramebuffer" | "ColorSprite" | "ColorSpriteFramebuffer" | "Sun" | "Pano") {
            return Self::Other;
        }
        match group {
            Some("TerrainMats") => Self::Terrain,
            Some("Ocean") => Self::Water,
            Some("Cloud") => Self::Cloud,
            _ if name.starts_with("CloudFluffy") || name == "CloudShMesh" => Self::Cloud,
            // Surfaces with a terrain material have their own groups, but are placed objects.
            Some(
                "Opaque" | "OpaqueTwoFace" | "AlphaTestOpaque" | "OpaqueDepthEqual" | "Decal" | "ObjectDecal" | "ObjectSkirt" | "Blended" | "BlendedWithBackfaces"
                | "BlendedWithBackfacesForeground" | "BlendedDepth" | "BlendedBackfacesNoDepth" | "BlendedBackground" | "OceanModel" | "Ghostly" | "Flames" | "Flowers"
                | "Trails",
            ) => Self::Object,
            _ => Self::Other,
        }
    }
}

/// What a vertex input means.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Meaning {
    Position,
    Colour,
    Normal,
    /// Texture coordinates, by set.
    Uv(u8),
    /// Baked light, three parts.
    Light(u8),
    Other(u8),
}

#[derive(Clone, Debug, PartialEq)]
pub struct Input {
    pub name: String,
    pub meaning: Meaning,
    pub location: u32,
}

#[derive(Clone, Debug, PartialEq)]
pub struct Texture {
    pub name: String,
    pub binding: u32,
}

/// One number, vector or matrix of a block.
#[derive(Clone, Debug, PartialEq)]
pub struct Member {
    pub name: String,
    /// 1 to 4 floats, or 16 for a matrix; 0 for what is not used here.
    pub floats: u32,
    /// Array length, 1 for a single one.
    pub count: u32,
    pub offset: u32,
}

#[derive(Clone, Debug, Default, PartialEq)]
pub struct Stage {
    pub inputs: Vec<Input>,
    /// Name and location.
    pub outputs: Vec<(String, u32)>,
    pub textures: Vec<Texture>,
    /// Blocks by binding.
    pub blocks: Vec<(u32, Vec<Member>)>,
}

impl Stage {
    pub fn member(&self, name: &str) -> Option<(u32, &Member)> {
        self.blocks.iter().find_map(|(b, m)| Some((*b, m.iter().find(|m| m.name == name)?)))
    }

    pub fn output(&self, name: &str) -> Option<u32> {
        self.outputs.iter().find(|o| o.0 == name).map(|o| o.1)
    }
}

/// The two stages of a `.ref` file.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Reflection {
    pub vertex: Stage,
    pub fragment: Stage,
}

/// A cursor that never reads past the end.
struct Bytes<'a>(&'a [u8]);

impl<'a> Bytes<'a> {
    fn take(&mut self, n: usize) -> Result<&'a [u8]> {
        let (a, b) = self.0.split_at_checked(n).context("the file ends too early")?;
        self.0 = b;
        Ok(a)
    }

    fn name(&mut self, n: usize) -> Result<String> {
        let b = self.take(n)?;
        let end = b.iter().position(|c| *c == 0).unwrap_or(n);
        Ok(String::from_utf8_lossy(&b[..end]).into_owned())
    }

    fn u16(&mut self) -> Result<u16> {
        self.take(2).map(|b| u16::from_le_bytes([b[0], b[1]]))
    }

    fn u32(&mut self) -> Result<u32> {
        self.take(4).map(|b| u32::from_le_bytes([b[0], b[1], b[2], b[3]]))
    }
}

impl Reflection {
    /// A file is a 16-byte head and a section for each stage.
    pub fn parse(bytes: &[u8]) -> Result<Self> {
        let mut b = Bytes(bytes);
        b.take(16)?;
        let vertex = stage(&mut b)?;
        let fragment = if b.0.len() > 44 { stage(&mut b).unwrap_or_default() } else { Stage::default() };
        Ok(Self { vertex, fragment })
    }
}

fn stage(b: &mut Bytes) -> Result<Stage> {
    let counts: [u8; 8] = b.take(8)?.try_into()?;
    let [_, _, blocks, inputs, outputs, textures, uniforms, extra] = counts;
    b.u32()?;
    b.name(32)?;
    let mut named: Vec<(String, Vec<Member>)> = Vec::new();
    for _ in 0..blocks {
        let (name, n) = (b.name(30)?, b.u16()?);
        ensure!(usize::from(n) * 36 <= b.0.len(), "more members than the file holds");
        let mut members = Vec::with_capacity(usize::from(n));
        for _ in 0..n {
            let name = b.name(28)?;
            let [kind, _] = b.take(2)?.try_into()?;
            let (count, offset) = (b.u16()?, b.u16()?);
            b.u16()?;
            let floats = match kind {
                1..=4 => u32::from(kind),
                35 => 16,
                _ => 0,
            };
            members.push(Member { name, floats, count: u32::from(count.max(1)), offset: u32::from(offset) });
        }
        named.push((name, members));
    }
    let mut out = Stage::default();
    for _ in 0..inputs {
        let name = b.name(28)?;
        let [_, semantic, location, _] = b.take(4)?.try_into()?;
        let meaning = match semantic {
            1 => Meaning::Position,
            2 => Meaning::Colour,
            3 => Meaning::Normal,
            5..=8 => Meaning::Uv(semantic - 5),
            13..=15 => Meaning::Light(semantic - 13),
            s => Meaning::Other(s),
        };
        out.inputs.push(Input { name, meaning, location: u32::from(location) });
    }
    for _ in 0..outputs {
        let name = b.name(28)?;
        let [_, _, _, location] = b.take(4)?.try_into()?;
        out.outputs.push((name, u32::from(location)));
    }
    for _ in 0..textures {
        let name = b.name(28)?;
        let [_, _, _, binding] = b.take(4)?.try_into()?;
        out.textures.push(Texture { name, binding: u32::from(binding) });
    }
    for _ in 0..uniforms {
        let name = b.name(30)?;
        let [_, binding] = b.take(2)?.try_into()?;
        b.u32()?;
        if let Some((_, members)) = named.iter().find(|n| n.0 == name) {
            out.blocks.push((u32::from(binding), members.clone()));
        }
    }
    b.take(usize::from(extra))?;
    Ok(out)
}

/// A shader as the install has it.
#[derive(Clone, Debug)]
pub struct Known {
    /// As in the game's list, without the variant.
    pub name: String,
    pub role: Role,
    file: PathBuf,
}

impl Known {
    /// The vertex shader's code.
    pub fn code(&self) -> Result<Vec<u32>> {
        let bytes = std::fs::read(&self.file)?;
        Ok(bytes.as_chunks::<4>().0.iter().map(|w| u32::from_le_bytes(*w)).collect())
    }

    pub fn reflection(&self) -> Result<Reflection> {
        let name = self.file.to_string_lossy();
        let path = PathBuf::from(format!("{}.ref", name.trim_end_matches(".vs.spv")));
        Reflection::parse(&std::fs::read(&path)?).with_context(|| format!("reading {}", path.display()))
    }
}

/// All shaders of an install by what the layer calls them.
#[derive(Default)]
pub struct Library {
    /// Vertex code can be shared by several shaders, so the fragment code decides.
    vertex: HashMap<u64, Vec<Known>>,
    fragment: HashMap<u64, Vec<String>>,
}

/// The compiled shaders of an install.
pub fn files(assets: &Path) -> Vec<PathBuf> {
    let dir = assets.join("initial/Data/Shaders/Bin");
    let mut all: Vec<PathBuf> = std::fs::read_dir(dir).into_iter().flatten().flatten().map(|e| e.path()).collect();
    all.sort();
    all
}

/// `Name-13f.win` of `Name-13f.win.vs.spv`.
fn stem(path: &Path) -> Option<&str> {
    let n = path.file_name()?.to_str()?;
    n.strip_suffix(".vs.spv").or_else(|| n.strip_suffix(".fs.spv"))
}

impl Library {
    /// Reads and names every shader; some thousand small files.
    pub fn read(assets: &Path) -> Result<Self> {
        let all: Vec<PathBuf> = files(assets).into_iter().filter(|f| stem(f).is_some()).collect();
        ensure!(!all.is_empty(), "the install has no shaders");
        let groups = groups(&assets.join("initial/Data/Resources/ShaderDefs.lua"));
        let threads = std::thread::available_parallelism().map_or(4, |n| n.get().min(8));
        let hashes: Vec<(usize, u64)> = std::thread::scope(|s| {
            let all = &all;
            let hash = move |i: usize| Some((i, capture::shader_file_hash(&std::fs::read(&all[i]).ok()?)?));
            let work: Vec<_> = (0..threads).map(|t| s.spawn(move || (t..all.len()).step_by(threads).filter_map(hash).collect::<Vec<_>>())).collect();
            work.into_iter().flat_map(|w| w.join().unwrap_or_default()).collect()
        });
        let mut out = Self::default();
        for (i, hash) in hashes {
            let Some(stem) = stem(&all[i]) else { continue };
            if all[i].to_string_lossy().ends_with(".vs.spv") {
                let name = stem.split('-').next().unwrap_or(stem).to_owned();
                let role = Role::of(&name, groups.get(&name).map(String::as_str));
                out.vertex.entry(hash).or_default().push(Known { name, role, file: all[i].clone() });
            } else {
                out.fragment.entry(hash).or_default().push(stem.to_owned());
            }
        }
        // Files come in no order from the threads.
        out.vertex.values_mut().for_each(|v| v.sort_by(|a, b| a.file.cmp(&b.file)));
        Ok(out)
    }

    /// The vertex shaders whose draws are part of the world: all the layer is asked to look at.
    pub fn world(&self) -> Vec<u64> {
        let mut all: Vec<u64> = self.vertex.iter().filter(|(_, k)| k.iter().any(|k| k.role != Role::Other)).map(|(h, _)| *h).collect();
        all.sort_unstable();
        all
    }

    /// The shader made of these two.
    pub fn find(&self, vertex: u64, fragment: u64) -> Option<&Known> {
        let known = self.vertex.get(&vertex)?;
        let names = self.fragment.get(&fragment);
        let same = |k: &&Known| names.is_some_and(|n| stem(&k.file).is_some_and(|s| n.iter().any(|n| n == s)));
        known.iter().find(same).or_else(|| known.iter().find(|k| k.role != Role::Other)).or_else(|| known.first())
    }
}

/// The `group` of each shader in the game's list.
fn groups(path: &Path) -> HashMap<String, String> {
    let text = std::fs::read_to_string(path).unwrap_or_default();
    let mut out = HashMap::new();
    for line in text.lines().filter(|l| !l.trim_start().starts_with("--")) {
        let Some(rest) = line.split_once("resource \"Shader\"").map(|l| l.1) else { continue };
        let quoted = |s: &str| s.split('"').nth(1).map(str::to_owned);
        let (Some(name), Some(group)) = (quoted(rest), rest.split_once("group").and_then(|g| quoted(g.1))) else { continue };
        out.insert(name, group);
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn menus_text_and_shadows_are_never_looked_at() {
        for (name, group) in [
            ("SlugFramebuffer", None),
            ("ImGui", None),
            ("TguiBox", Some("Blended")),
            ("Sprite", Some("Sprites")),
            ("VideoTextureRender", Some("Opaque")),
            ("DebugText", Some("Blended")),
            ("DepthPrepass", Some("DepthPrepass")),
            ("MeshMotion", Some("Motion")),
            ("SomethingNew", None),
        ] {
            assert_eq!(Role::of(name, group), Role::Other, "{name}");
        }
        assert_eq!(Role::of("AvatarHair", Some("Opaque")), Role::Object);
        assert_eq!(Role::of("SandSh", Some("TerrainMats")), Role::Terrain);
    }

    #[test]
    fn a_short_file_is_an_error() {
        assert!(Reflection::parse(&[]).is_err());
        let mut b = vec![0u8; 16 + 8 + 4 + 32];
        assert_eq!(Reflection::parse(&b).unwrap(), Reflection::default());
        b[16 + 3] = 2;
        assert!(Reflection::parse(&b).is_err(), "two inputs that are not there");
    }

    #[test]
    fn the_installs_shaders_have_names() {
        let Some(root) = data::testing::game_root("the_installs_shaders_have_names") else { return };
        let assets = data::game::install::resolve_assets_dir(&root);
        let start = std::time::Instant::now();
        let lib = Library::read(&assets).unwrap();
        println!("{} vertex shaders, {} of the world, in {:?}", lib.vertex.len(), lib.world().len(), start.elapsed());
        assert!(lib.world().len() > 100);
        let world: Vec<&Known> = lib.vertex.values().flatten().filter(|k| k.role != Role::Other).collect();
        for k in &world {
            let r = k.reflection().unwrap();
            assert!(!r.vertex.blocks.is_empty(), "{} reads no constants", k.name);
        }
        let mesh = world.iter().find(|k| k.name == "MeshSh").unwrap().reflection().unwrap();
        assert_eq!(mesh.vertex.member("u_model").map(|m| (m.1.floats, m.1.offset)), Some((16, 0)));
        assert!(mesh.vertex.member("u_viewProj").is_some());
        assert!(mesh.fragment.textures.iter().any(|t| t.name == "u_diffuse1Tex"));
        assert!(mesh.vertex.inputs.iter().any(|i| i.meaning == Meaning::Position));
        // Damaged files are errors or odd data, never a panic.
        let bytes = std::fs::read(files(&assets).into_iter().find(|f| f.to_string_lossy().ends_with("MeshSh-13f.win.ref")).unwrap()).unwrap();
        for at in 0..bytes.len() {
            let mut b = bytes.clone();
            b[at] = 255;
            let _ = Reflection::parse(&b);
            let _ = Reflection::parse(&bytes[..at]);
        }
    }
}
