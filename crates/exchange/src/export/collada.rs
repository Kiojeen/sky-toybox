//! COLLADA 1.4.1.

use super::textures::tex_key;
use crate::scene::{ExportMesh, ExportSceneData};
use anyhow::Result;
use std::collections::HashMap;
use std::fs::File;
use std::io::{BufWriter, Write};
use std::path::Path;

pub(super) fn xml_escape(s: &str) -> String {
    s.replace('&', "&amp;")
        .replace('<', "&lt;")
        .replace('>', "&gt;")
        .replace('"', "&quot;")
}

/// Turn arbitrary text into a valid XML NCName for COLLADA `id`/`sid` attributes.
pub(super) fn xml_id(prefix: &str, s: &str) -> String {
    let mut out = String::with_capacity(prefix.len() + s.len());
    out.push_str(prefix);
    for c in s.chars() {
        out.push(if c.is_ascii_alphanumeric() || c == '_' || c == '-' || c == '.' {
            c
        } else {
            '_'
        });
    }
    if !out.starts_with(|c: char| c.is_ascii_alphabetic() || c == '_') {
        out.insert(0, '_');
    }
    out
}

pub(super) fn write_collada_dae(
    scene: &ExportSceneData,
    dae_path: &Path,
    tex_map: &HashMap<String, String>,
) -> Result<()> {
    let mut f = BufWriter::new(File::create(dae_path)?);
    writeln!(f, r#"<?xml version="1.0" encoding="utf-8"?>"#)?;
    writeln!(f, r#"<COLLADA xmlns="http://www.collada.org/2005/11/COLLADASchema" version="1.4.1">"#)?;
    writeln!(
        f,
        "  <asset><contributor><authoring_tool>Sky Toybox</authoring_tool></contributor>\
         <created>1970-01-01T00:00:00</created><modified>1970-01-01T00:00:00</modified>\
         <unit name=\"meter\" meter=\"1\"/><up_axis>Y_UP</up_axis></asset>"
    )?;

    // Stable, collision-free image ids per texture name.
    let mut tex_names: Vec<&String> = tex_map.keys().collect();
    tex_names.sort();
    let image_id: HashMap<&str, String> = tex_names
        .iter()
        .enumerate()
        .map(|(i, name)| (name.as_str(), xml_id(&format!("img{i}_"), name)))
        .collect();

    writeln!(f, "  <library_images>")?;
    for name in &tex_names {
        writeln!(
            f,
            "    <image id=\"{id}\" name=\"{id}\"><init_from>{}</init_from></image>",
            xml_escape(&tex_map[*name]),
            id = image_id[name.as_str()]
        )?;
    }
    writeln!(f, "  </library_images>")?;

    let exported = |mesh: &ExportMesh| !mesh.positions.is_empty() && !mesh.indices.is_empty();

    writeln!(f, "  <library_effects>")?;
    for (idx, mesh) in scene.meshes.iter().enumerate() {
        if !exported(mesh) {
            continue;
        }
        writeln!(f, "    <effect id=\"fx_{idx}\"><profile_COMMON>")?;
        let img = image_id.get(tex_key(mesh).as_str());
        if let Some(img) = img {
            writeln!(
                f,
                "      <newparam sid=\"surf_{idx}\"><surface type=\"2D\"><init_from>{img}</init_from></surface></newparam>"
            )?;
            writeln!(
                f,
                "      <newparam sid=\"samp_{idx}\"><sampler2D><source>surf_{idx}</source></sampler2D></newparam>"
            )?;
        }
        writeln!(f, "      <technique sid=\"common\"><lambert><diffuse>")?;
        if img.is_some() {
            writeln!(f, "        <texture texture=\"samp_{idx}\" texcoord=\"UVMap\"/>")?;
        } else {
            writeln!(
                f,
                "        <color sid=\"diffuse\">{:.4} {:.4} {:.4} 1.0</color>",
                mesh.base_color_rgba[0], mesh.base_color_rgba[1], mesh.base_color_rgba[2]
            )?;
        }
        writeln!(f, "      </diffuse></lambert></technique>")?;
        writeln!(f, "    </profile_COMMON></effect>")?;
    }
    writeln!(f, "  </library_effects>")?;

    writeln!(f, "  <library_materials>")?;
    for (idx, mesh) in scene.meshes.iter().enumerate() {
        if !exported(mesh) {
            continue;
        }
        let mname = xml_escape(&mesh.name);
        writeln!(
            f,
            "    <material id=\"mat_{idx}\" name=\"{mname}\"><instance_effect url=\"#fx_{idx}\"/></material>"
        )?;
    }
    writeln!(f, "  </library_materials>")?;

    writeln!(f, "  <library_geometries>")?;
    for (idx, mesh) in scene.meshes.iter().enumerate() {
        if !exported(mesh) {
            continue;
        }
        let n = mesh.positions.len();
        let has_n = mesh.normals.len() == n;
        let has_uv = mesh.uvs.len() == n;
        let gname = xml_escape(&mesh.name);
        writeln!(f, "    <geometry id=\"geom_{idx}\" name=\"{gname}\"><mesh>")?;
        write!(f, "      <source id=\"pos_{idx}\"><float_array id=\"pos_arr_{idx}\" count=\"{}\">", n * 3)?;
        for p in &mesh.positions {
            write!(f, "{:.6} {:.6} {:.6} ", p[0], p[1], p[2])?;
        }
        writeln!(f, "</float_array><technique_common><accessor source=\"#pos_arr_{idx}\" count=\"{n}\" stride=\"3\"><param name=\"X\" type=\"float\"/><param name=\"Y\" type=\"float\"/><param name=\"Z\" type=\"float\"/></accessor></technique_common></source>")?;
        if has_n {
            write!(f, "      <source id=\"nrm_{idx}\"><float_array id=\"nrm_arr_{idx}\" count=\"{}\">", n * 3)?;
            for v in &mesh.normals {
                write!(f, "{:.5} {:.5} {:.5} ", v[0], v[1], v[2])?;
            }
            writeln!(f, "</float_array><technique_common><accessor source=\"#nrm_arr_{idx}\" count=\"{n}\" stride=\"3\"><param name=\"X\" type=\"float\"/><param name=\"Y\" type=\"float\"/><param name=\"Z\" type=\"float\"/></accessor></technique_common></source>")?;
        }
        if has_uv {
            write!(f, "      <source id=\"uv_{idx}\"><float_array id=\"uv_arr_{idx}\" count=\"{}\">", n * 2)?;
            for uv in &mesh.uvs {
                // COLLADA, like OBJ, puts the texture origin at the bottom-left.
                write!(f, "{:.6} {:.6} ", uv[0], 1.0 - uv[1])?;
            }
            writeln!(f, "</float_array><technique_common><accessor source=\"#uv_arr_{idx}\" count=\"{n}\" stride=\"2\"><param name=\"S\" type=\"float\"/><param name=\"T\" type=\"float\"/></accessor></technique_common></source>")?;
        }
        writeln!(f, "      <vertices id=\"verts_{idx}\"><input semantic=\"POSITION\" source=\"#pos_{idx}\"/></vertices>")?;
        write!(f, "      <triangles count=\"{}\" material=\"mat_{idx}\"><input semantic=\"VERTEX\" source=\"#verts_{idx}\" offset=\"0\"/>", mesh.indices.len() / 3)?;
        if has_n {
            write!(f, "<input semantic=\"NORMAL\" source=\"#nrm_{idx}\" offset=\"0\"/>")?;
        }
        if has_uv {
            write!(f, "<input semantic=\"TEXCOORD\" source=\"#uv_{idx}\" offset=\"0\" set=\"0\"/>")?;
        }
        write!(f, "<p>")?;
        for &ix in &mesh.indices[..mesh.indices.len() / 3 * 3] {
            write!(f, "{ix} ")?;
        }
        writeln!(f, "</p></triangles></mesh></geometry>")?;
    }
    writeln!(f, "  </library_geometries>")?;

    writeln!(f, "  <library_visual_scenes><visual_scene id=\"Scene\" name=\"Scene\">")?;
    for (idx, mesh) in scene.meshes.iter().enumerate() {
        if !exported(mesh) {
            continue;
        }
        let nname = xml_escape(&mesh.name);
        writeln!(
            f,
            "    <node id=\"node_{idx}\" name=\"{nname}\" type=\"NODE\"><instance_geometry url=\"#geom_{idx}\"><bind_material><technique_common>\
             <instance_material symbol=\"mat_{idx}\" target=\"#mat_{idx}\"><bind_vertex_input semantic=\"UVMap\" input_semantic=\"TEXCOORD\" input_set=\"0\"/></instance_material>\
             </technique_common></bind_material></instance_geometry></node>"
        )?;
    }
    writeln!(f, "  </visual_scene></library_visual_scenes>")?;
    writeln!(f, "  <scene><instance_visual_scene url=\"#Scene\"/></scene>")?;
    writeln!(f, "</COLLADA>")?;
    f.flush()?;
    Ok(())
}
