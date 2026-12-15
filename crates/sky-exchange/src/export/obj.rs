//! Wavefront OBJ with its material library.

use super::textures::{safe_file_stem, tex_key};
use crate::scene::{ExportAlpha, ExportSceneData};
use anyhow::Result;
use std::collections::HashMap;
use std::fs::File;
use std::io::{BufWriter, Write};
use std::path::Path;

pub(super) fn write_obj_mtl(
    scene: &ExportSceneData,
    obj_path: &Path,
    mtl_path: &Path,
    tex_map: &HashMap<String, String>,
) -> Result<()> {
    let mtl_filename = mtl_path
        .file_name()
        .and_then(|n| n.to_str())
        .unwrap_or("materials.mtl");
    let mut obj = BufWriter::new(File::create(obj_path)?);
    let mut mtl = BufWriter::new(File::create(mtl_path)?);
    writeln!(obj, "# Exported from Sky Toybox")?;
    writeln!(obj, "mtllib {mtl_filename}")?;

    let mut v_off = 1usize;
    let mut vt_off = 1usize;
    let mut vn_off = 1usize;

    for (idx, mesh) in scene.meshes.iter().enumerate() {
        let mat_name = format!("mat_{idx}_{}", safe_file_stem(&mesh.name));
        writeln!(mtl, "newmtl {mat_name}")?;
        writeln!(
            mtl,
            "Kd {:.5} {:.5} {:.5}",
            mesh.base_color_rgba[0], mesh.base_color_rgba[1], mesh.base_color_rgba[2]
        )?;
        writeln!(mtl, "Ka 0.15 0.15 0.15")?;
        writeln!(mtl, "Ks 0.10 0.10 0.10")?;
        writeln!(mtl, "Ns 32.0")?;
        if let Some(rel) = tex_map.get(&tex_key(mesh)) {
            writeln!(mtl, "map_Kd {rel}")?;
            if mesh.alpha != ExportAlpha::Opaque {
                writeln!(mtl, "map_d {rel}")?;
            }
        }
        writeln!(mtl)?;

        writeln!(obj, "o {}_{idx}", safe_file_stem(&mesh.name))?;
        writeln!(obj, "usemtl {mat_name}")?;
        for p in &mesh.positions {
            writeln!(obj, "v {:.6} {:.6} {:.6}", p[0], p[1], p[2])?;
        }
        for uv in &mesh.uvs {
            writeln!(obj, "vt {:.6} {:.6}", uv[0], 1.0 - uv[1])?;
        }
        for n in &mesh.normals {
            writeln!(obj, "vn {:.6} {:.6} {:.6}", n[0], n[1], n[2])?;
        }
        let has_uv = mesh.uvs.len() == mesh.positions.len();
        let has_n = mesh.normals.len() == mesh.positions.len();
        for tri in mesh.indices.as_chunks::<3>().0 {
            let a = tri[0] as usize;
            let b = tri[1] as usize;
            let c = tri[2] as usize;
            let fmt_v = |i: usize| -> String {
                match (has_uv, has_n) {
                    (true, true) => format!("{}/{}/{}", v_off + i, vt_off + i, vn_off + i),
                    (true, false) => format!("{}/{}", v_off + i, vt_off + i),
                    (false, true) => format!("{}//{}", v_off + i, vn_off + i),
                    (false, false) => format!("{}", v_off + i),
                }
            };
            writeln!(obj, "f {} {} {}", fmt_v(a), fmt_v(b), fmt_v(c))?;
        }
        v_off += mesh.positions.len();
        vt_off += mesh.uvs.len();
        vn_off += mesh.normals.len();
    }
    obj.flush()?;
    mtl.flush()?;
    Ok(())
}
