//! The shared GPU picture cache. Home, the Guide and tag previews keep
//! their own keys and share the upload and replacement path.

use std::collections::HashMap;
use std::sync::Arc;

use dear_imgui_rs::TextureId;
use dear_imgui_wgpu::ExternalTextureId;

use crate::app::map_pack::Picture;
use crate::viewport::Gpu;

struct Texture {
    _texture: wgpu::Texture,
    id: ExternalTextureId,
    /// The picture it holds.
    from: Arc<Picture>,
}

/// The grid's UI-only state: the pictures on the GPU, by row key.
#[derive(Default)]
pub struct MapListUi {
    textures: HashMap<String, Texture>,
    bsp_world: Option<u64>,
}

impl MapListUi {
    /// Share the same row pictures between the World, Problems and Squads.
    /// Only recompose the map while open, or for an explicit capture.
    pub(super) fn bsp_pictures(&mut self, gpu: &mut Gpu<'_>, app: &mut crate::app::App) {
        let world = app.session.world_rev();
        if self.bsp_world != Some(world) {
            self.forget(gpu, "bsp/");
            self.bsp_world = Some(world);
        }
        if app.scenario_bsps().len() < 2 { return; }
        let r = &app.areas.rendered;
        if r.pictures.atlas.is_none() && !r.pictures.open && r.open_menu != Some(true)
            && !r.pictures.requested.replace(false)
        {
            return;
        }
        app.prepare_bsp_map();
        let r = &mut app.areas.rendered;
        r.pictures.upload_rows(|i, pic| self.picture(gpu, &format!("bsp/{i}"), pic));
        if !r.pictures.open { r.hover = None; }
        if (std::mem::take(&mut r.pictures.open) || r.open_menu == Some(true))
            && let Some(pic) = app.bsp_map_picture()
        {
            app.areas.rendered.pictures.texture = self.picture(gpu, "bsp/map", &pic);
        }
    }

    /// A picture on the GPU under `key` (its own namespace beside the
    /// rows'), uploaded when new or changed: for other windows' pictures
    /// (the Tags tool's bitmap preview).
    pub fn picture(&mut self, gpu: &mut Gpu<'_>, key: &str, pic: &Arc<Picture>) -> Option<TextureId> {
        self.texture(gpu, key, pic)
    }

    /// The picture on the GPU under `key`, if there is one.
    pub fn held(&self, key: &str) -> Option<TextureId> {
        self.textures.get(key).map(|t| t.id.texture_id())
    }

    /// Drop the pictures whose key starts with `prefix`: a window whose
    /// rows changed frees what it uploaded (the Browser's thumbnails).
    pub fn forget(&mut self, gpu: &mut Gpu<'_>, prefix: &str) {
        let keys: Vec<String> = self
            .textures
            .keys()
            .filter(|k| k.starts_with(prefix))
            .cloned()
            .collect();
        for key in keys {
            if let Some(old) = self.textures.remove(&key) {
                let _ = gpu.renderer.unregister_external_texture(old.id);
            }
        }
    }

    /// The picture for row `key` on the GPU, uploaded when new or changed.
    fn texture(&mut self, gpu: &mut Gpu<'_>, key: &str, pic: &Arc<Picture>) -> Option<TextureId> {
        if let Some(t) = self.textures.get(key)
            && Arc::ptr_eq(&t.from, pic)
        {
            return Some(t.id.texture_id());
        }
        if let Some(old) = self.textures.remove(key) {
            let _ = gpu.renderer.unregister_external_texture(old.id);
        }
        if pic.width == 0
            || pic.height == 0
            || pic.rgba.len() != (pic.width * pic.height * 4) as usize
        {
            return None;
        }
        let size = wgpu::Extent3d {
            width: pic.width,
            height: pic.height,
            depth_or_array_layers: 1,
        };
        let texture = gpu.device.create_texture(&wgpu::TextureDescriptor {
            label: Some("map picture"),
            size,
            mip_level_count: 1,
            sample_count: 1,
            dimension: wgpu::TextureDimension::D2,
            // Dear ImGui takes texels as sRGB-encoded already (the
            // viewport's note), and the pictures are.
            format: wgpu::TextureFormat::Rgba8Unorm,
            usage: wgpu::TextureUsages::TEXTURE_BINDING | wgpu::TextureUsages::COPY_DST,
            view_formats: &[],
        });
        gpu.queue.write_texture(
            wgpu::TexelCopyTextureInfo {
                texture: &texture,
                mip_level: 0,
                origin: wgpu::Origin3d::ZERO,
                aspect: wgpu::TextureAspect::All,
            },
            &pic.rgba,
            wgpu::TexelCopyBufferLayout {
                offset: 0,
                bytes_per_row: Some(4 * pic.width),
                rows_per_image: Some(pic.height),
            },
            size,
        );
        let view = texture.create_view(&Default::default());
        let id = match gpu.renderer.register_external_texture(&view) {
            Ok(id) => id,
            Err(e) => {
                eprintln!("map picture: {e}");
                return None;
            }
        };
        let tid = id.texture_id();
        self.textures.insert(
            key.to_owned(),
            Texture {
                _texture: texture,
                id,
                from: Arc::clone(pic),
            },
        );
        Some(tid)
    }
}
