use scenario_edit::{BlockKind, layout::BLOCKS};
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};

use crate::app::App;
use crate::app::frame::Link;
use crate::app::frame::sync::place_address;
use crate::app::graph::Address;
use crate::app::places;
use crate::app::world_tool::WorldTool;
use crate::restart_record::{CameraRecord, PlacementKey};

#[derive(Serialize, Deserialize)]
struct WorldRecord {
    version: u32,
    camera: CameraRecord,
    lens: f32,
    tool: String,
    selection: Vec<Placement>,
    unidentified: usize,
}

#[derive(Serialize, Deserialize)]
struct Placement {
    block: String,
    id: PlacementKey,
}

impl Placement {
    fn capture(app: &App, block: BlockKind, index: usize) -> Option<Self> {
        let block = app.session.scenario()?.block(block);
        Some(Self {
            block: places::slug(block.def.label),
            id: PlacementKey::capture(block, index)?,
        })
    }

    fn resolve(&self, app: &App) -> Option<(BlockKind, usize)> {
        let kind = BLOCKS
            .iter()
            .find(|block| places::slug(block.label) == self.block)?
            .kind;
        let block = app.session.scenario()?.block(kind);
        Some((kind, self.id.resolve(block)?))
    }
}

pub(super) fn save(app: &App) -> Option<impl Serialize> {
    if !app.session.is_open() && app.loaded_halo1().is_none() && app.loaded_evolved().is_none() {
        return None;
    }
    let indices = app.session.selection();
    let selection: Vec<_> = indices
        .iter()
        .filter_map(|&(kind, index)| Placement::capture(app, kind, index))
        .collect();
    Some(WorldRecord {
        version: 1,
        camera: CameraRecord::from_camera(app.session.camera()),
        lens: app.camera_fov(),
        tool: app.world_tool().id().to_owned(),
        unidentified: indices.len() - selection.len(),
        selection,
    })
}

pub(super) fn restore(app: &mut App, value: &Value) -> Result<Value, String> {
    let record: WorldRecord =
        serde_json::from_value(value.clone()).map_err(|why| why.to_string())?;
    if record.version != 1 {
        return Err("unknown World record version".into());
    }
    let camera = record
        .camera
        .camera()
        .ok_or("the World camera is invalid")?;
    if !(crate::camera::MIN_FOV..=crate::camera::MAX_FOV).contains(&record.lens) {
        return Err("the World lens is invalid".into());
    }
    let tool = if let Some(tool) = WorldTool::from_id(&record.tool) {
        match app.take_world_tool(tool) {
            Ok(()) => Some(tool.id()),
            Err(why) => {
                app.notice(format!(
                    "Restart: World tool {} was skipped ({why})",
                    record.tool
                ));
                None
            }
        }
    } else {
        app.notice(format!(
            "Restart: World tool {} is unavailable",
            record.tool
        ));
        None
    };
    let resolved: Vec<_> = record
        .selection
        .iter()
        .filter_map(|p| p.resolve(app))
        .collect();
    let missed = record.unidentified + record.selection.len() - resolved.len();
    if missed > 0 {
        app.notice(format!("Restart: {missed} World selections were skipped because their identities could not be resolved"));
    }
    app.session.select_many(resolved);
    app.frame.selection_seen = match app.session.selection().as_slice() {
        [one] => Some(*one),
        _ => None,
    };
    app.set_camera_fov(record.lens);
    *app.session.camera_mut() = camera;
    app.frame.level_framed = true;
    app.frame.level_fit = None;
    Ok(json!({
        "camera": record.camera,
        "lens": record.lens,
        "tool": tool,
        "selection": record.selection.iter().filter(|p| p.resolve(app).is_some()).collect::<Vec<_>>(),
        "skipped": missed
    }))
}

pub(super) fn link(app: &App, link: &Link) -> Value {
    let placement = match &link.address {
        Address::Other { kind, rest } if kind == "place" => places::find(app, rest)
            .ok()
            .flatten()
            .and_then(|p| Placement::capture(app, p.kind, p.index)),
        _ => None,
    };
    json!({
        "address": link.address.to_string(),
        "lens": link.lens,
        "selection": link.selection,
        "scope": link.scope.json(),
        "placement": placement
    })
}

/// Resolve a placement link against this level, never against its saved slot.
pub(super) fn resolve_link(app: &App, value: &mut Value) -> bool {
    let Some(address) = value["address"]
        .as_str()
        .and_then(|a| a.strip_prefix("place:"))
    else {
        return true;
    };
    let Some((saved_map, _)) = address
        .rsplit_once('/')
        .and_then(|(rest, _)| rest.rsplit_once('/'))
    else {
        return false;
    };
    let Some(map) = places::here_map(app).filter(|map| map == saved_map) else {
        return false;
    };
    let Some((kind, index)) = serde_json::from_value::<Placement>(value["placement"].clone())
        .ok()
        .and_then(|p| p.resolve(app))
    else {
        return false;
    };
    let Some(address) = place_address(&map, kind, index) else {
        return false;
    };
    value["address"] = json!(address.to_string());
    true
}
