//! The map grid's cards, shown in the viewport while no map is open: a
//! map with a card ([`crate::app::map_cards`]) has a thumbnail of its
//! picture beside the game's name for it, and on hover the whole picture,
//! the name, the description and a dim line saying where the file comes
//! from. A map with none keeps its file name and icon, and its tooltip
//! says what it is. The pictures share one GPU cache, keyed by row.
use std::collections::HashMap;
use std::sync::Arc;

use dear_imgui_rs::{TextureId, Ui};
use dear_imgui_wgpu::ExternalTextureId;
use editor_core::MapSource;
use editor_core::halo1::H1Source;
use editor_core::map_groups::MapGroup;

use crate::app::map_pack::Picture;
use crate::theme::{self, icon};
use crate::viewport::Gpu;

/// The thumbnail's height in points.
pub const THUMB: f32 = 18.0;
/// The tooltip's width for the picture and the description, in points.
pub const WRAP: f32 = 260.0;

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
}

/// One row of the list.
pub struct Row<'a> {
    /// Unique in the list: the widget's ID and the picture's cache key
    /// (`map-<name>`, `pack-<map>`, `pkg-<key>`, `h1-<name>`).
    pub key: String,
    /// The game's name for the map, else its file name.
    pub label: &'a str,
    /// Shown before the label when there is no picture.
    pub icon: &'a str,
    pub selected: bool,
    pub picture: Option<&'a Arc<Picture>>,
    /// Wrapped and dim under the name in the tooltip; may be empty.
    pub description: &'a str,
    /// The tooltip's last, dim line: the file and where it comes from.
    pub from: &'a str,
}

impl MapListUi {
    /// A picture on the GPU under `key` (its own namespace beside the
    /// rows'), uploaded when new or changed: for other windows' pictures
    /// (the Tags tool's bitmap preview).
    pub fn picture(&mut self, gpu: &mut Gpu<'_>, key: &str, pic: &Arc<Picture>) -> Option<TextureId> {
        self.texture(gpu, key, pic)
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

/// Where the open Halo 2 source's maps come from, for the dim line.
pub fn halo2_place(source: &MapSource) -> String {
    match source {
        MapSource::Disc(_) => "on the Halo 2 disc".to_owned(),
        MapSource::Folder(dir) => format!("in {}", dir.display()),
        MapSource::Loose(file) => match file.parent() {
            Some(dir) => format!("in {}", dir.display()),
            None => String::new(),
        },
    }
}

/// Where the open Halo 1 source's maps come from, for the dim line.
pub fn halo1_place(source: &H1Source) -> String {
    match source {
        H1Source::Disc { .. } => "on the Halo 1 disc (read only)".to_owned(),
        H1Source::Folder { dir, .. } => format!("in {} (read only)", dir.display()),
    }
}

pub fn map_icon(group: MapGroup) -> &'static str {
    match group {
        MapGroup::SharedAndMenu => icon::LAYERS,
        MapGroup::Halo1Sandbox => icon::MOUNTAIN,
        MapGroup::Packages => icon::PACKAGE,
        _ => icon::MAP,
    }
}

/// Draw a heading when the next visible row starts a section.
pub fn section(ui: &Ui, last: &mut Option<MapGroup>, group: MapGroup) {
    if *last == Some(group) {
        return;
    }
    *last = Some(group);
    if group == MapGroup::SharedAndMenu {
        theme::section(ui, format!("{}  {}", map_icon(group), group.label()));
        ui.text_disabled("Shared resources and menu screens");
    } else {
        theme::section(ui, group.label());
    }
}

