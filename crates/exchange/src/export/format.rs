//! The formats a scene can be written in.

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ExportFormat {
    FbxBinary,
    Glb,
    BlenderBundle,
    ObjMtl,
    ColladaDae,
}

impl ExportFormat {
    pub const ALL: [ExportFormat; 5] = [
        ExportFormat::FbxBinary,
        ExportFormat::Glb,
        ExportFormat::BlenderBundle,
        ExportFormat::ObjMtl,
        ExportFormat::ColladaDae,
    ];

    pub fn label(self) -> &'static str {
        match self {
            Self::FbxBinary => "FBX 7.4 Binary (.fbx)",
            Self::Glb => "glTF 2.0 Binary (.glb)",
            Self::BlenderBundle => "Blender (.blend / .py + .glb)",
            Self::ObjMtl => "Wavefront (.obj + .mtl)",
            Self::ColladaDae => "COLLADA (.dae)",
        }
    }

    pub fn extension(self) -> &'static str {
        match self {
            Self::FbxBinary => "fbx",
            Self::Glb => "glb",
            Self::BlenderBundle => "blend",
            Self::ObjMtl => "obj",
            Self::ColladaDae => "dae",
        }
    }
}
