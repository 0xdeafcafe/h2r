//! Shared by the disc worker and the open-map reader. A weapon uses the
//! broadside camera of its tag preview so the barrel stays visible at 20 pt.

use std::collections::HashMap;
use std::io::{Read, Seek};

use assets::ResourceFiles;
use map::{FourCC, Map, TagId};
use scenario_edit::native_view::preview::{self, Matrix, Piece};
use tags::localization::StringId;
use tags::object::Context;

use crate::app::map_pack::Picture;
use crate::app::{attach, object_light};
use super::draw::{self, Skin, Tri};

/// The object or model `id` of `map` at rest. What is seen through is left
/// out, but for leaves, which are cut out.
pub(super) fn model<R: Read + Seek>(
    map: &mut Map<R>,
    ctx: &mut Option<Context>,
    files: &mut ResourceFiles,
    (group, id): (FourCC, TagId),
    leafy: bool,
    size: [u32; 2],
) -> Result<Picture, String> {
    if ctx.is_none() {
        *ctx = Some(Context::read(map).map_err(|e| format!("the map's tags: {e}"))?);
    }
    let ctx = ctx.as_ref().ok_or("no tags")?;
    let pieces = match &group.0 {
        b"mode" => vec![(preview::render_model(map, files, id)?, Matrix::IDENTITY)],
        b"hlmt" => {
            let model = ctx.resolve_model(id, StringId(0)).map_err(|e| format!("the model: {e}"))?;
            let shape = model.render_model.ok_or("it has no render model")?;
            vec![(preview::render_model(map, files, shape.id)?, Matrix::IDENTITY)]
        }
        _ => attach::object_at_rest(map, ctx, files, id, None, &mut Vec::new())?,
    };
    draw_thumbnail(map, files, pieces.iter().map(|(piece, at)| (piece, *at)), leafy, size, Some(group))
}

pub(super) fn draw_thumbnail<'a, R: Read + Seek>(
    map: &mut Map<R>,
    files: &mut ResourceFiles,
    pieces: impl IntoIterator<Item = (&'a Piece, Matrix)>,
    leafy: bool,
    size: [u32; 2],
    group: Option<FourCC>,
) -> Result<Picture, String> {
    let mut pieces = pieces.into_iter().peekable();
    let value = pieces.peek().and_then(|(root, _)| root.base_value());
    let gain = object_light::auto_brightness(value) / object_light::DEFAULT_BRIGHTNESS;
    let (mut tris, mut skins) = (Vec::new(), Vec::new());
    for (piece, at) in pieces {
        let through = preview::see_through_maps(map, files, piece).unwrap_or_default();
        let model = &piece.model.model;
        let mut known: HashMap<(u16, bool), Option<usize>> = HashMap::new();
        let parts = model.draws.iter().map(|d| (d, false)).chain(model.transparents.iter().map(|d| (d, true)));
        for (part, clear) in parts {
            let skin = *known.entry((part.material, clear)).or_insert_with(|| {
                let image = if clear { through.get(&part.material) } else { piece.model.base_map(part.material) };
                let skin = image.and_then(|i| Skin::new(i.width, i.height, i.rgba.clone(), clear || leafy));
                (!clear || skin.as_ref().is_some_and(|s| s.holes)).then(|| {
                    skins.push(skin);
                    skins.len() - 1
                })
            });
            let from = part.first_index as usize;
            let (Some(skin), Some(corners)) = (skin, model.indices.get(from..from + part.index_count as usize)) else { continue };
            for t in corners.as_chunks::<3>().0 {
                let [Some(a), Some(b), Some(c)] = t.map(|i| model.vertices.get(i as usize)) else { continue };
                tris.push(Tri { at: [a, b, c].map(|v| at.point(v.position)), uv: [a, b, c].map(|v| v.uv), skin });
            }
        }
    }
    draw::object(&tris, &skins, size, gain, group)
}
