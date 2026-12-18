//! The stage's caches of meshes and textures: generated, handed over by a worker, or read on demand.
use super::*;

impl AvatarRenderState {
    /// Makes a mesh that has no file (level terrain) available to map placements whose
    /// `mesh_name` is `name` and that have no `custom_path`.
    pub fn insert_generated_mesh(&mut self, name: &str, mesh: Arc<GameMesh>) {
        self.mesh_cache.insert(name.to_string(), Some(mesh));
    }

    /// Puts a mesh read elsewhere (a worker thread) where `custom_path` placements find it.
    pub fn insert_mesh_file(&mut self, path: &std::path::Path, mesh: Arc<GameMesh>) {
        self.mesh_cache.insert(format!("path:{}", path.display()), Some(mesh));
    }

    /// Forgets a level's generated meshes and the files only it used.
    pub fn forget_meshes(&mut self, gone: impl Fn(&str) -> bool) {
        self.mesh_cache.retain(|k, _| !gone(k));
    }

    /// Looks for the placements' meshes again at the next `sync_map`: one that was missing has
    /// arrived.
    pub fn map_changed(&mut self) {
        self.last_map_sig = Default::default();
    }

    /// Makes an sRGB texture that has no game file (an imported model's) available under
    /// `name` to placements and to export.
    pub fn insert_generated_texture(
        &mut self,
        device: &wgpu::Device,
        queue: &wgpu::Queue,
        name: &str,
        rgba: Arc<(u32, u32, Vec<u8>)>,
    ) {
        let img = DecodedImage {
            width: rgba.0,
            height: rgba.1,
            srgb: true,
            is_single_channel: false,
            rgba: rgba.2.clone(),
        };
        let entry = Arc::new(upload_rgba_texture(device, queue, &img, name));
        self.tex_cache.insert(name.to_string(), Some(entry));
        self.generated_rgba.insert(name.to_string(), rgba);
    }

    /// Draws `picture` wherever the game's texture `name` is used; `None` goes back to the
    /// game's. Pixels are in the order and colour space the texture decodes to.
    pub fn repaint(&mut self, name: &str, picture: Option<Arc<(u32, u32, Vec<u8>)>>) {
        match picture {
            Some(p) => self.repaints.insert(name.to_owned(), p),
            None => self.repaints.remove(name),
        };
        self.tex_cache.remove(name);
        self.tex_cache.remove(&format!("lin:{name}"));
        // Parts hold on to their textures: build those again.
        for a in &mut self.avatars {
            a.last_outfit_sig.clear();
        }
        self.map_parts.retain(|p| p.gpu.is_none() || p.diffuse_tex_name != name);
        self.last_map_sig = Default::default();
    }

    /// Whether `insert_generated_mesh` / `insert_generated_texture` already hold `name`.
    pub fn has_generated(&self, name: &str) -> bool {
        self.generated_rgba.contains_key(name) || matches!(self.mesh_cache.get(name), Some(Some(_)))
    }

    pub(super) fn get_or_load_mesh(&mut self, catalog: &AssetCatalog, name: &str) -> Option<Arc<GameMesh>> {
        if let Some(m) = self.mesh_cache.get(name) {
            return m.clone();
        }
        let loaded = match catalog.load_mesh(name) {
            Some(read) => match read {
                Ok(m) => Some(Arc::new(m)),
                Err(e) => {
                    eprintln!("Failed to load mesh {name}: {e:#}");
                    None
                }
            },
            None => None,
        };
        self.mesh_cache.insert(name.to_string(), loaded.clone());
        loaded
    }

    /// Load a `.mesh` from an explicit file path through the shared mesh cache.
    pub(super) fn get_or_load_mesh_path(&mut self, path: &std::path::Path) -> Option<Arc<GameMesh>> {
        let key = format!("path:{}", path.display());
        if let Some(m) = self.mesh_cache.get(&key) {
            return m.clone();
        }
        let loaded = match load_mesh_file(path) {
            Ok(m) => Some(Arc::new(m)),
            Err(e) => {
                eprintln!("Failed to load mesh file {}: {e:#}", path.display());
                None
            }
        };
        self.mesh_cache.insert(key, loaded.clone());
        loaded
    }

    pub(super) fn get_or_load_tex(
        &mut self,
        device: &wgpu::Device,
        queue: &wgpu::Queue,
        catalog: &AssetCatalog,
        name: &str,
        force_linear: bool,
    ) -> Option<Arc<GpuTextureEntry>> {
        if name.is_empty() || name == "None" {
            return None;
        }
        let cache_key = if force_linear {
            format!("lin:{name}")
        } else {
            name.to_string()
        };
        if let Some(t) = self.tex_cache.get(&cache_key) {
            return t.clone();
        }
        let loaded = match catalog.resolve_image_path(name) {
            Some(path) => match load_ktx_file(path) {
                Ok(mut img) => {
                    if let Some(p) = self.repaints.get(name) {
                        (img.width, img.height) = (p.0, p.1);
                        img.rgba.clone_from(&p.2);
                    }
                    if force_linear {
                        img.srgb = false;
                    }
                    Some(Arc::new(upload_rgba_texture(device, queue, &img, name)))
                }
                Err(e) => {
                    eprintln!("Failed to load texture {name}: {e:#}");
                    None
                }
            },
            None => None,
        };
        self.tex_cache.insert(cache_key, loaded.clone());
        loaded
    }
}
