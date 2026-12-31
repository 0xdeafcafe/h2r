//! What the art screens (Material, Effect, Picture) draw from the shown map:
//! pictures and models, each read so the window never waits on the disc. A
//! screen asks for one each frame until it is in, and has it once: it keeps
//! what it made of it on the device.
//!
//! How a read runs is each build's own ([`Reads`], [`Again`]): natively on a
//! worker, or inline everywhere but the window ([`App::aside`]); in the
//! browser once the disc's worker has sent its bytes.

use std::sync::Arc;

use map::TagId;
use native_render::gpu::Image;
#[cfg(feature = "native")]
use game_render::native_objects_glue::host::LightRules;
#[cfg(feature = "native")]
use tags::object::Context;
use scenario_edit::native_view::preview::{self, MaterialPreview, Matrix, Setting, Shape};
use tags_material::ShaderLibrary;

use super::bitmap_preview::{Skin, Users, Ways, Worn};
use super::fx::render;
use super::graph_picture::{self, Mesh};
use super::map_pack::Picture;
use super::shader::{self, ShaderRead};
use super::{App, item_glyph, object_light, shader_users, tag_api};
pub(crate) use super::object_light::LightKey;
use scenario_edit::geometry::Camera;

#[cfg(feature = "native")]
mod aside;
#[cfg(feature = "native")]
pub(crate) use aside::{Again, Disc, Reads};
#[cfg(not(feature = "native"))]
pub(crate) use super::disc_reads::{Again, Disc, Reads};

/// A shape is lit as an object of this kind is (`obje +0`): one that only
/// stands there.
#[cfg(feature = "native")]
pub(super) const SCENERY: u8 = 6;

pub(crate) type Got<V> = Result<V, String>;

/// What a read of [`Disc`] is of: its kind, and which.
pub(crate) type Place = (&'static str, u64);

/// What [`Disc::read`] says while its bytes are on their way. It is no
/// answer: nothing may keep it, and asking again a frame later is how the
/// bytes come.
pub(crate) const READING: &str = "Reading it from the disc";

/// Whether `why` is [`READING`], said by itself or about something.
pub(crate) fn is_reading(why: &str) -> bool {
    why.ends_with(READING)
}

/// Which map reads are of: the open level's count of what it opened, and the
/// map browsed instead of it.
pub(crate) type MapKey = (u64, Option<String>);

/// A material of the disc, ready to draw on a shape, with what its tag
/// says: one can read where the other does not.
pub(crate) struct DiscLook {
    pub drawn: Got<MaterialPreview>,
    pub read: Got<ShaderRead>,
}

/// An object an effect is fired from: where its markers are, and its box.
pub(crate) struct Thing {
    pub markers: Vec<(String, Matrix)>,
    pub bounds: Option<([f32; 3], [f32; 3])>,
}

/// Which look: the shader, the count of the document's changes, the shape,
/// the light.
pub(crate) type LookKey = (TagId, u64, Shape, LightKey);

/// The art screens' reads.
#[derive(Default)]
pub(crate) struct ArtReads {
    of: MapKey,
    images: Reads<String, Image>,
    marks: Reads<String, Image>,
    meshes: Reads<TagId, Mesh>,
    looks: Reads<LookKey, DiscLook>,
    systems: Reads<(TagId, u64), render::System>,
    things: Reads<TagId, Thing>,
    weapons: Reads<String, Picture>,
    pub(super) users: Reads<(), shader_users::Graph>,
    /// Who draws a bitmap, and what they are drawn as, for its preview.
    pub(super) bitmap_users: Reads<String, Users>,
    pub(super) worn: Reads<String, Worn>,
    /// The same of all that wear the picture in front, for its row of cards.
    pub(super) worn_by: Reads<String, Worn>,
    pub(super) skins: Reads<(String, [u32; 2]), Arc<Skin>>,
    pub(super) ways: Reads<(String, TagId, Option<usize>), Arc<Ways>>,
}

impl App {
    /// The map the art screens read from: what one keeps is of this map.
    #[cfg(feature = "native")]
    pub(crate) fn art_map(&self) -> MapKey {
        (self.session.world_rev(), self.browsing().map(str::to_owned))
    }

    /// The read of `key` once it is in, of the kind `of` names. `job` makes
    /// the read.
    pub(super) fn art_read<K, V, J>(
        &mut self,
        key: &K,
        of: fn(&mut ArtReads) -> &mut Reads<K, V>,
        job: impl FnOnce(&Self) -> Result<J, String>,
    ) -> Option<Got<V>>
    where
        K: Clone + PartialEq,
        V: Send + 'static,
        J: FnOnce() -> Got<V> + Send + 'static,
    {
        let map = self.art_map();
        if self.art_reads.of != map {
            self.art_reads = ArtReads {
                of: map,
                ..ArtReads::default()
            };
        }
        let from = self.reads_from();
        let mut reads = std::mem::take(of(&mut self.art_reads));
        let got = reads.get(key, from, || job(self));
        *of(&mut self.art_reads) = reads;
        got
    }

    /// The bitmap at `path`, its first image, once it is read.
    pub(crate) fn art_image(&mut self, path: &str) -> Option<Got<Image>> {
        self.art_picture(path, |art| &mut art.images, graph_picture::read_image)
    }

    /// One mark of the bitmap at `path`, as a decal lays it, once it is read.
    pub(crate) fn art_mark(&mut self, path: &str) -> Option<Got<Image>> {
        self.art_picture(path, |art| &mut art.marks, graph_picture::read_mark)
    }

    fn art_picture(
        &mut self,
        path: &str,
        of: fn(&mut ArtReads) -> &mut Reads<String, Image>,
        read: fn(&mut super::edited_map::AnyMap, &mut assets::ResourceFiles, TagId) -> Option<Image>,
    ) -> Option<Got<Image>> {
        self.art_read(
            &path.to_owned(),
            of,
            |app| {
                let id = tag_api::find_tag(app.shown_tags(), &format!("bitm:{path}"))
                    .ok_or_else(|| format!("this map has no picture {path}"))?;
                let map = app
                    .shown_map()
                    .map_err(|e| format!("{e}: a picture is a bitmap of the open map"))?;
                let path = path.to_owned();
                Ok(move || {
                    let (mut map, mut files) = map.open()?;
                    read(&mut map, &mut files, id)
                        .ok_or_else(|| format!("{path} did not decode"))
                })
            },
        )
    }

    /// The model of `object` once it is read.
    pub(crate) fn art_mesh(&mut self, object: TagId) -> Option<Got<Mesh>> {
        self.art_read(
            &object,
            |art| &mut art.meshes,
            |app| {
                let map = app.shown_map()?;
                Ok(move || {
                    let (mut map, mut files) = map.open()?;
                    graph_picture::read_mesh(&mut map, &mut files, object)
                })
            },
        )
    }

    /// The picture of the item `key` names (`weap:path`, `eqip:path`, or a
    /// collection's `itmc:path`, whose first weapon it is), once it is read
    /// ([`crate::ui::kit::weapon_mark`]): its glyph in the game, else a
    /// weapon's own outline.
    pub(crate) fn art_weapon(&mut self, key: &str) -> Option<Got<Picture>> {
        self.art_read(
            &key.to_owned(),
            |art| &mut art.weapons,
            |app| {
                let tags = app.shown_tags();
                let is = |id: TagId, group: &[u8; 4]| tags.tag(id).is_some_and(|t| t.group.0 == *group);
                // A list has Halo 1's and Halo 3's items of other levels too.
                let own = item_glyph::is_import(key).then(|| (app.data_root(), key.to_owned()));
                let here = match tag_api::find_tag(tags, key) {
                    Some(mut id) => {
                        if is(id, b"itmc") {
                            let links = tags.tag_refs(id, app.session.scenario()).links;
                            let weapon = links.iter().map(|link| link.tag).find(|to| is(*to, b"weap"));
                            id = weapon.ok_or("it has no weapon")?;
                        }
                        Some((app.shown_map()?, app.wanted_glyph(id), is(id, b"weap"), id))
                    }
                    None if own.is_some() => None,
                    None => return Err("this map has no such tag".to_owned()),
                };
                Ok(move || {
                    if let Some(glyph) = own.and_then(|(data, key)| item_glyph::imported_by_key(&data, &key)) {
                        return Ok(glyph);
                    }
                    let (map, glyph, weapon, id) = here.ok_or("this map has no such tag")?;
                    let (mut map, mut files) = map.open()?;
                    if let Some(glyph) = glyph.and_then(|wanted| wanted.read(&mut map)) {
                        return Ok(glyph);
                    }
                    if !weapon {
                        return Err("it has no glyph".to_owned());
                    }
                    let ctx = tags::object::Context::read(&mut map).map_err(|e| e.to_string())?;
                    let piece = preview::object(&mut map, &ctx, &mut files, id, None)?;
                    weapon_mark(&piece, &preview::markers(&ctx, piece.mode)?)
                })
            },
        )
    }

    /// The disc's material `shader` on `shape` in the level's light, with
    /// its unsaved edits, once it is read.
    pub(crate) fn art_look(&mut self, key: &LookKey) -> Option<Got<DiscLook>> {
        if !self.tables_in() {
            return None;
        }
        let (shader, _, shape, light) = *key;
        #[cfg(feature = "native")]
        self.follow_object_lights();
        self.art_read(
            key,
            |art| &mut art.looks,
            |app| {
                let map = app.shown_map()?;
                let palette = app.session.scene_palette.clone();
                let read_only = app.shown_tags().refusal(shader).map(str::to_owned);
                Ok(move || {
                    let (mut map, mut files) = map.open()?;
                    let camera = Camera::default();
                    #[cfg(feature = "native")]
                    let light = light.resolve(&camera, |floor| {
                        let rules = Context::read(&mut map).map_err(|e| e.to_string());
                        let rules = rules.and_then(|tags| LightRules::of(&mut map, &tags)).unwrap_or_default();
                        rules.over(floor, SCENERY)
                    }).light;
                    #[cfg(not(feature = "native"))]
                    let light = light.resolve(&camera);
                    let read = ShaderLibrary::read(&mut map)
                        .map_err(|e| e.to_string())
                        .and_then(|mut lib| shader::read_from(&mut lib, shader))
                        .map(|read| ShaderRead { read_only, ..read });
                    let setting = Setting {
                        shape,
                        light: Some(object_light::shape_light(&light)),
                        ..Setting::default()
                    };
                    let palette = palette.as_ref();
                    let drawn =
                        preview::material_in(&mut map, &mut files, shader, setting, palette);
                    Ok(DiscLook { drawn, read })
                })
            },
        )
    }
}

/// An effect's.
impl App {
    /// The particle `key.0` as the game's own draw takes it, with its
    /// edits at the document's count `key.1`, once it is read.
    pub(crate) fn art_system(&mut self, key: &(TagId, u64)) -> Option<Got<render::System>> {
        let particle = key.0;
        self.art_read(
            key,
            |art| &mut art.systems,
            |app| {
                let map = app.shown_map()?;
                Ok(move || {
                    let (mut map, mut files) = map.open()?;
                    render::build(&mut map, &mut files, particle)
                })
            },
        )
    }

    /// Where the markers of `object` are, once it is read.
    pub(crate) fn art_thing(&mut self, object: TagId) -> Option<Got<Thing>> {
        self.art_read(
            &object,
            |art| &mut art.things,
            |app| {
                let map = app.shown_map()?;
                Ok(move || {
                    let (mut map, mut files) = map.open()?;
                    let ctx = tags::object::Context::read(&mut map).map_err(|e| e.to_string())?;
                    let piece = preview::object(&mut map, &ctx, &mut files, object, None)?;
                    let markers = preview::markers(&ctx, piece.mode)?;
                    let at = |m: &preview::ModelMarker| {
                        (m.name.clone(), preview::marker_frame(&piece, m))
                    };
                    Ok(Thing {
                        markers: markers.iter().map(at).collect(),
                        bounds: piece.bounds(),
                    })
                })
            },
        )
    }
}

/// How dark a seam of a weapon's picture is.
const SEAM: f32 = 0.6;

/// The outline of the weapon `piece`, white with its seams cut in, its
/// barrel to the right.
fn weapon_mark(piece: &preview::Piece, markers: &[preview::ModelMarker]) -> Got<Picture> {
    use weapon_glyph::draw::{Tri, Weapon, icon};
    let model = &piece.model.model;
    let mut tris = Vec::new();
    for part in &model.draws {
        let from = part.first_index as usize;
        let Some(corners) = model.indices.get(from..from + part.index_count as usize) else { continue };
        for three in corners.as_chunks::<3>().0 {
            let [Some(a), Some(b), Some(c)] = three.map(|i| model.vertices.get(i as usize)) else { continue };
            tris.push(Tri { p: [a, b, c].map(|v| v.position), n: [a, b, c].map(|v| v.normal), id: u32::from(part.material) });
        }
    }
    let markers = markers.iter().map(|m| (m.name.clone(), preview::marker_frame(piece, m).position)).collect();
    let [width, height] = crate::ui::kit::weapon_mark::TEXELS.map(|n| n as usize);
    let (icon, _) = icon(&Weapon { label: "weapon".to_owned(), tris, markers }, width, height).map_err(|e| e.to_string())?;
    let rgba = icon.cover.iter().zip(&icon.cut).flat_map(|(cover, cut)| {
        let ink = ((1.0 - SEAM * cut.min(1.0)) * 255.0).round() as u8;
        [ink, ink, ink, (cover.min(1.0) * 255.0).round() as u8]
    }).collect();
    Ok(Picture { width: icon.width as u32, height: icon.height as u32, rgba })
}
