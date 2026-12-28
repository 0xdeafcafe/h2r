//! The game's own pictures for Studio's cards, and those of the things of its
//! palettes (docs/apps/studio-web/web-editor.md, "The game's pictures"): what
//! `h2studio` draws on its worker, a map at a time. The page runs these in a
//! worker of its own and keeps what comes out in the browser's own storage.
//! It is made of the visitor's game, and goes nowhere else.

use std::collections::HashMap;

use editor_core::MapSource;
use level_read::looks;
use level_read::sight::Standing;
use map::{FourCC, TagId, TagQuery};
use scenario_edit::scene::SceneBuilder;
use serde::Serialize;
use tag_pictures::art::{self, Of};
use tag_pictures::ask::{Ask, What};
use tag_pictures::draw::{self, Skin, Tri};
use tag_pictures::{MODELS, Picture, bitmap_picture, scene_model};

/// One of the asks, drawn or not. Its pixels follow those of the ones before
/// it, as RGBA.
#[derive(Debug, PartialEq, Serialize)]
pub struct Drawn {
    id: String,
    width: u32,
    height: u32,
    /// Why there is none.
    #[serde(skip_serializing_if = "Option::is_none")]
    why: Option<String>,
}

fn said(e: impl std::fmt::Display) -> String {
    format!("{e:#}")
}

/// An object to draw: its place among the asks, its kind and its tag.
struct Model {
    ask: usize,
    group: FourCC,
    id: TagId,
    leafy: bool,
    size: [u32; 2],
}

/// Draws what `asks` name of the map `level` of `disc`.
pub fn draw(disc: &MapSource, level: &str, asks: &[Ask]) -> Result<(Vec<Drawn>, Vec<u8>), String> {
    let mut map = disc.open_map(level).map_err(said)?;
    let mut files = looks::files(disc, level).map_err(said)?;
    let mut came: Vec<Option<Result<Picture, String>>> = asks.iter().map(|_| None).collect();
    let mut models = Vec::new();
    let mut standing = None;
    for (n, ask) in asks.iter().enumerate() {
        let tag = |group: FourCC, path: &str| map.tag(TagQuery::NameInGroup(path, group)).map(|t| t.id).map_err(|e| format!("{path}: {e}"));
        let model = |group: FourCC, path: &str, leafy, size| {
            let id = tag(group, path)?;
            Ok::<_, String>(Model { ask: n, group, id, leafy, size })
        };
        let got = match &ask.what {
            What::Art => match art::place(&ask.id).ok_or("the game has none for it") {
                Err(why) => Err(why.to_owned()),
                Ok(place) => match place.of {
                    Of::Model(group) => match model(FourCC(*group), place.path, false, draw::LARGE) {
                        Ok(model) => {
                            models.push(model);
                            continue;
                        }
                        Err(why) => Err(why),
                    },
                    Of::Image(image) => tag(tags::shader::BITM, place.path)
                        .and_then(|id| bitmap_picture(&mut map, &mut files, id, image))
                        .and_then(|picture| art::made(&ask.id, picture)),
                },
            },
            What::Object { group, path, leafy } => match tags::defs::parse_fourcc(group).filter(|g| MODELS.contains(&&g.0)) {
                None => Err(format!("{group} is not seen")),
                Some(group) => match model(group, path, *leafy, draw::SIZE) {
                    Ok(model) => {
                        models.push(model);
                        continue;
                    }
                    Err(why) => Err(why),
                },
            },
            What::Sheet { group, path } => match tags::defs::parse_fourcc(group) {
                None => Err(format!("{group} is no kind of tag")),
                Some(group) => tag(group, path).and_then(|id| {
                    let read = if group == tags::shader::BITM {
                        bitmap_picture(&mut map, &mut files, id, 0)?
                    } else {
                        let read = structure_import::level::shader_picture(&mut map, &mut files, id, path, &mut HashMap::new(), &mut Vec::new());
                        let p = read.ok_or_else(|| format!("{path} has no picture of its own"))?;
                        Picture { width: p.width, height: p.height, rgba: p.rgba }
                    };
                    draw::sheet(read.width, read.height, read.rgba, draw::SIZE)
                }),
            },
            What::Loose { spots } => match spots.iter().find(|(name, ..)| name == level) {
                None => Err(format!("{level} does not have it")),
                Some((_, bsp, object)) => {
                    let stands = standing.get_or_insert_with(|| Standing::open(disc, level).map_err(said));
                    stands.as_mut().map_err(|why| why.clone()).and_then(|stands| loose(stands, *bsp, *object))
                }
            },
        };
        came[n] = Some(got);
    }
    if !models.is_empty() {
        let mut raw = disc.resources(level).map_err(said)?;
        let mut scene = SceneBuilder::new(&mut map, &mut raw, looks::files(disc, level).map_err(said)?);
        scene.objects(models.iter().map(|m| m.id));
        let scene = scene.finish();
        for m in models {
            let mesh = scene.objects.get(&m.id).and_then(|at| scene.models.get(*at)).ok_or_else(|| "it has no model that reads".to_owned());
            let picture = mesh.and_then(|mesh| scene_model(&scene, mesh, Some(m.group), m.leafy, m.size));
            let ask = &asks[m.ask];
            came[m.ask] = Some(if ask.what == What::Art { picture.and_then(|p| art::made(&ask.id, p)) } else { picture });
        }
    }
    let mut pixels = Vec::new();
    let drawn = asks.iter().zip(came).map(|(ask, got)| {
        let id = ask.id.clone();
        match got.unwrap_or_else(|| Err("it was not drawn".to_owned())) {
            Ok(picture) => {
                pixels.extend_from_slice(&picture.rgba);
                Drawn { id, width: picture.width, height: picture.height, why: None }
            }
            Err(why) => Drawn { id, width: 0, height: 0, why: Some(why) },
        }
    });
    let drawn = drawn.collect();
    Ok((drawn, pixels))
}

/// An object of a level's own geometry.
fn loose(standing: &mut Standing, bsp: u32, object: u32) -> Result<Picture, String> {
    let sight = standing.object(bsp, object).ok_or("nothing of it is drawn")?;
    let tris: Vec<Tri> =
        sight.faces.iter().map(|f| Tri { at: f.corners.map(|c| c.position), uv: f.corners.map(|c| c.uv), skin: f.skin }).collect();
    let skins: Vec<Option<Skin>> =
        sight.skins.into_iter().map(|s| s.picture.and_then(|p| Skin::new(p.width, p.height, p.rgba, s.cut_out))).collect();
    draw::object(&tris, &skins, draw::SIZE, 1.0, None)
}

#[cfg(all(target_arch = "wasm32", feature = "module"))]
mod exports {
    use crate::buildings::with_disc;
    use crate::editor::{page_region_key, path_arg, save};
    use crate::{answer, registry};

    use super::*;

    /// What a picture of a map is kept under: the map as `h2w_tag_list_key`
    /// takes it, and what draws them. Answers the key.
    ///
    /// # Safety
    /// `path_ptr..+path_len` is from `h2w_alloc` (or `path_len` is 0).
    #[unsafe(no_mangle)]
    pub unsafe extern "C" fn h2w_pictures_key(handle: u32, path_ptr: *const u8, path_len: u32) -> u32 {
        // SAFETY: the caller's contract.
        let path = unsafe { path_arg(path_ptr, path_len) };
        answer(page_region_key(handle, &path).map(|key| format!("{key} {} {}", tag_pictures::RULES, art::PICKED)))
    }

    /// Draws the asks (a JSON list of [`Ask`]) of the first map of `files`,
    /// which are as `h2w_buildings_key` takes them. The pixels go in the
    /// binary result, one after the other; answers the list of [`Drawn`].
    ///
    /// # Safety
    /// Each pointer and length is from `h2w_alloc`, or the length is 0.
    #[unsafe(no_mangle)]
    pub unsafe extern "C" fn h2w_pictures_draw(files_ptr: *const u8, files_len: u32, asks_ptr: *const u8, asks_len: u32) -> u32 {
        // SAFETY: the caller's contract.
        let (files, asks) = unsafe { (path_arg(files_ptr, files_len), path_arg(asks_ptr, asks_len)) };
        let _ = registry();
        answer(with_disc(&files, |disc| {
            let of: Asked = serde_json::from_str(&asks).map_err(|e| e.to_string())?;
            let (drawn, pixels) = draw(disc, &of.level, &of.asks)?;
            save(pixels);
            Ok(drawn)
        }))
    }

    #[derive(serde::Deserialize)]
    struct Asked {
        level: String,
        asks: Vec<Ask>,
    }
}
