//! The tree of nodes a binary FBX file is made of.

use glam::{Mat4, Quat, Vec3};

#[derive(Clone)]
pub(super) enum FbxProp {
    I32(i32),
    I64(i64),
    F64(f64),
    Str(String),
    Raw(Vec<u8>),
    ArrI32(Vec<i32>),
    ArrF64(Vec<f64>),
}

pub(super) struct FbxNode {
    name: String,
    props: Vec<FbxProp>,
    children: Vec<FbxNode>,
}

impl FbxNode {
    pub(super) fn new(name: &str) -> Self {
        Self {
            name: name.to_string(),
            props: Vec::new(),
            children: Vec::new(),
        }
    }
    pub(super) fn p_str(mut self, s: &str) -> Self {
        self.props.push(FbxProp::Str(s.to_string()));
        self
    }
    pub(super) fn p_raw(mut self, r: Vec<u8>) -> Self {
        self.props.push(FbxProp::Raw(r));
        self
    }
    pub(super) fn p_i32(mut self, v: i32) -> Self {
        self.props.push(FbxProp::I32(v));
        self
    }
    pub(super) fn p_i64(mut self, v: i64) -> Self {
        self.props.push(FbxProp::I64(v));
        self
    }
    pub(super) fn p_f64(mut self, v: f64) -> Self {
        self.props.push(FbxProp::F64(v));
        self
    }
    pub(super) fn p_arr_i32(mut self, a: Vec<i32>) -> Self {
        self.props.push(FbxProp::ArrI32(a));
        self
    }
    pub(super) fn p_arr_f64(mut self, a: Vec<f64>) -> Self {
        self.props.push(FbxProp::ArrF64(a));
        self
    }
    pub(super) fn child(mut self, c: FbxNode) -> Self {
        self.children.push(c);
        self
    }

    pub(super) fn write_to(&self, buf: &mut Vec<u8>) {
        let header_pos = buf.len();
        buf.extend_from_slice(&[0u8; 13]); // end_offset(4), num_props(4), prop_list_len(4), name_len(1)
        let name_bytes = self.name.as_bytes();
        buf[header_pos + 12] = name_bytes.len() as u8;
        buf.extend_from_slice(name_bytes);

        let props_start = buf.len();
        for p in &self.props {
            match p {
                FbxProp::I32(v) => {
                    buf.push(b'I');
                    buf.extend_from_slice(&v.to_le_bytes());
                }
                FbxProp::I64(v) => {
                    buf.push(b'L');
                    buf.extend_from_slice(&v.to_le_bytes());
                }
                FbxProp::F64(v) => {
                    buf.push(b'D');
                    buf.extend_from_slice(&v.to_le_bytes());
                }
                FbxProp::Str(s) => {
                    buf.push(b'S');
                    let sb = s.as_bytes();
                    buf.extend_from_slice(&(sb.len() as u32).to_le_bytes());
                    buf.extend_from_slice(sb);
                }
                FbxProp::Raw(r) => {
                    buf.push(b'R');
                    buf.extend_from_slice(&(r.len() as u32).to_le_bytes());
                    buf.extend_from_slice(r);
                }
                FbxProp::ArrI32(arr) => {
                    buf.push(b'i');
                    buf.extend_from_slice(&(arr.len() as u32).to_le_bytes());
                    buf.extend_from_slice(&0u32.to_le_bytes()); // uncompressed
                    buf.extend_from_slice(&((arr.len() * 4) as u32).to_le_bytes());
                    for &v in arr {
                        buf.extend_from_slice(&v.to_le_bytes());
                    }
                }
                FbxProp::ArrF64(arr) => {
                    buf.push(b'd');
                    buf.extend_from_slice(&(arr.len() as u32).to_le_bytes());
                    buf.extend_from_slice(&0u32.to_le_bytes()); // uncompressed
                    buf.extend_from_slice(&((arr.len() * 8) as u32).to_le_bytes());
                    for &v in arr {
                        buf.extend_from_slice(&v.to_le_bytes());
                    }
                }
            }
        }
        let prop_list_len = (buf.len() - props_start) as u32;
        for ch in &self.children {
            ch.write_to(buf);
        }
        if !self.children.is_empty() {
            buf.extend_from_slice(&[0u8; 13]);
        }
        let end_offset = buf.len() as u32;
        buf[header_pos..header_pos + 4].copy_from_slice(&end_offset.to_le_bytes());
        buf[header_pos + 4..header_pos + 8].copy_from_slice(&(self.props.len() as u32).to_le_bytes());
        buf[header_pos + 8..header_pos + 12].copy_from_slice(&prop_list_len.to_le_bytes());
    }
}

/// Column-major 4x4 for FBX matrix properties.
pub(super) fn mat_f64(m: Mat4) -> Vec<f64> {
    m.to_cols_array().iter().map(|&v| v as f64).collect()
}

/// A Model node with local translation, rotation (FBX's default XYZ order: X applied first)
/// and scale.
pub(super) fn fbx_model(id: i64, name: &str, kind: &str, t: Vec3, r: Quat, s: Vec3) -> FbxNode {
    let (rz, ry, rx) = r.to_euler(glam::EulerRot::ZYX);
    let vec_p = |prop: &str, v: [f64; 3]| {
        FbxNode::new("P")
            .p_str(prop)
            .p_str(prop)
            .p_str("")
            .p_str("A")
            .p_f64(v[0])
            .p_f64(v[1])
            .p_f64(v[2])
    };
    FbxNode::new("Model")
        .p_i64(id)
        .p_str(&format!("{name}\x00\x01Model"))
        .p_str(kind)
        .child(FbxNode::new("Version").p_i32(232))
        .child(
            FbxNode::new("Properties70")
                .child(vec_p("Lcl Translation", [t.x as f64, t.y as f64, t.z as f64]))
                .child(vec_p(
                    "Lcl Rotation",
                    [rx.to_degrees() as f64, ry.to_degrees() as f64, rz.to_degrees() as f64],
                ))
                .child(vec_p("Lcl Scaling", [s.x as f64, s.y as f64, s.z as f64])),
        )
        .child(FbxNode::new("Shading").p_i32(1))
        .child(FbxNode::new("Culling").p_str("CullingOff"))
}
