//! The picture that lies on the faces of a material, as the UV layout and
//! the Model screen's Wrap show it.

use std::sync::Arc;

use geometry_edit::{Target, TargetKind};
use map::TagId;
use scenario_edit::scene::{BitmapRole, bitmap_role, shader_bitmaps};
use serde_json::json;

use crate::app::map_pack::Picture;
use crate::app::model_view::bright;
use crate::app::{App, tag_api};

/// The diffuse picture of `material` of target `t`, solid and as bright as it
/// takes to see it. In the browser an error may be
/// [`crate::app::art_reads::READING`].
pub(in crate::ui) fn picture(app: &App, t: Target, material: u16) -> Result<Arc<Picture>, String> {
    let key = (u64::from(t.tag.0) << 32) | (u64::from(t.index) << 16) | u64::from(material);
    app.disc().read(("wrap picture", key), || read(app, t, material))
}

fn read(app: &App, t: Target, material: u16) -> Result<Arc<Picture>, String> {
    let material = usize::from(material);
    let mut map = app.open_shown_map_edited()?;
    let shader: TagId = match t.kind {
        TargetKind::ModeSection => {
            let model = tag_api::read_tag(app.shown_tags(), t.tag)?;
            let named = model["fields"]["materials"][material]["shader"].as_str().ok_or("it has no such material")?;
            tag_api::lookup(app.shown_tags(), &json!(named))?
        }
        TargetKind::Cluster | TargetKind::InstanceDef => {
            let all = scenario_edit::geometry::bsp_shaders(&mut map, t.tag).map_err(|e| e.to_string())?;
            *all.get(material).ok_or("it has no such material")?
        }
        TargetKind::Coll => return Err("nothing is drawn on it".to_owned()),
    };
    let (_, bitmaps) = shader_bitmaps(&mut map, shader).map_err(|e| e.to_string())?;
    let named = |id: TagId| map.tag(id).ok().and_then(|t| t.name.as_deref());
    let own = bitmaps.iter().find(|&&id| named(id).is_some_and(|name| bitmap_role(name) == BitmapRole::Diffuse));
    let id = own.or(bitmaps.first()).ok_or("the material has no picture")?;
    let picture = app.bitmap_picture(*id, 0)?;
    Ok(Arc::new(bright::shown(&picture, bright::usual(&picture))))
}
