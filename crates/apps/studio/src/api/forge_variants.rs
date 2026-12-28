//! `forge.*`: Forge map variants as documents and the Forge palette
//! (docs/apps/studio/agent-api/agent-api.md, "Forge variants and items";
//! `app/forge_variants.rs`, `app/assets/forge.rs`). A variant opens with
//! `shell.open {asset}`, the asset a `map-variant` item's id or a saved
//! file's `forge:<map>:<file>`; a field edit runs the window's own
//! command ([`Action::Forge`]) and a save writes the item the window's
//! Save writes (`App::save_forge_item`), so the document window and the
//! calls leave the same state.

use serde_json::{Value, json};
use studio_proto::{code, method as m};
use agent_proto::forge::{ToolParams, method::TOOL};

use super::{MethodDef, P, Provider, Reply, def, err};
use crate::App;
use crate::app::assets::{self, Query, Root};
use crate::app::forge_variants::{
    ForgeAction, ITEMS_KIND, parse_target, things, value_from_json,
};
use forge_doc::{BlockKind, Value as FieldValue};
use crate::app::{Action, Doc, Refused};

/// The provider.
#[derive(Default)]
pub struct ForgeVariants;

/// The default row count of a list.
const DEFAULT_LIMIT: usize = 200;

const LIST: MethodDef = def(
    m::FORGE_VARIANT_LIST,
    "The Forge map variants, of every map: the rows of the Browser's Forge variants kind (asset.list answers the same with that kind). First the `map-variant` items of the packages that are on (`source` package, `asset` the item's id `item:<package>:<n>`, `package` its package), then the variants a player saved in the game (`source` saved, `asset` `forge:<map>:<file>`) and the ones fetched from Live (`source` live, which do not open: `editable` false). `things` is the number of entries a variant adds or edits. Every word of `query` must match the name, the map, the file or the package",
    r#"{"query?":"string","limit?":"integer"}"#,
    r#"{"root":"forge","rows":"[{asset,root,kind,name,map,file,source,package,editable,badge,id,base,things,maps}]","total":"integer","limit":"integer","truncated":"boolean","maps":"[string]","kinds":"[string]","problems":"[string]"}"#,
    r#"{"query":"castle"}"#,
);

const READ: MethodDef = def(
    m::FORGE_VARIANT_READ,
    "A Forge map variant's things: each entry it adds (`target` added:<op>) and each entry of the base map it edits or removes (`target` base:<block>:<index>), with the fields the variant writes, each with its `type` (bool, int, float, vec2, vec3, vec4, text, tag) and the value its last write gives it (a tag is <group>:<path>, null for none). `item` is the tag the entry places, `piece` its block-out definition, `notes` what the variant says of it beside its fields (a property, an area, a shown flag). `package` is the package the variant is an item of, null for one saved in the game. With no `asset`, the open variant; the open document answers with its unsaved edits (`dirty`)",
    r#"{"asset?":"string (item:<package>:<n> or forge:<map>:<file>)"}"#,
    r#"{"asset":"string","map":"string","file":"string","name":"string","author":"string","description":"string","ops":"integer","things":"[{target,block,added,removed,item,piece,notes,fields:[{field,type,value}]}]","dirty":"boolean","open":"boolean","package":"string|null","selected":"string|null"}"#,
    "{}",
);

const SET: MethodDef = def(
    m::FORGE_VARIANT_SET,
    "For field games, give a nonempty sorted list of engine indices for a scenery object, crate or machine. This appends one property and selects the object. Otherwise set a field the open Forge map variant writes of one entry: the value of the write that gives the field its value is replaced, so the edit adds no op. The value keeps the field's type (a number for an int or a float, a list of numbers for a vector, a string, <group>:<path> or null for a tag) and the document must still validate (`forge_doc::validate`); a field the variant does not write is refused, since Forge sets it. One undo step of the document (doc.undo). `asset` opens that variant first. Answers the document as forge.variant.read does",
    r#"{"asset?":"string (item:<package>:<n> or forge:<map>:<file>)","target":"string (added:<op> or base:<block>:<index>)","field":"string","value":"any"}"#,
    r#"{"asset":"string","things":"[{target,block,added,removed,item,piece,notes,fields}]","dirty":"boolean","open":"boolean"}"#,
    r#"{"target":"added:1","field":"position","value":[4,5,6]}"#,
);

const SAVE: MethodDef = def(
    m::FORGE_VARIANT_SAVE,
    "Save the open Forge map variant as a `map-variant` item of a package: `package`, else the edit target, else Unsorted (`scratch`). The item the variant was opened from is written again when it is that package's; a variant of another package, or one saved in the game, becomes a new item at map-variants/<map>/<name>.h2mapvariant, and the document is that item from then on (`asset`). The game lists a package's variants with the ones saved in it; the store's files under <data>/map-variants are never written",
    r#"{"package?":"string (a local package's id)"}"#,
    r#"{"asset":"string","saved":"boolean","dirty":"boolean","edit_target":"string","path":"string","log":"[string]"}"#,
    "{}",
);

const PLACE: MethodDef = def(
    m::FORGE_VARIANT_PLACE,
    "Place a palette item in the open Forge map variant: an add op with tag `item` and position `at`, in the block the palette puts such a tag in, or in `block`. With `marker` instead of `block` and `item`, a player spawn or a goal (the palette's spawns and goals): an add op of the starting points or the netgame flags, the goal with its flag type. Netgame equipment writes the spawner collection and game types. The document must still validate. With the own game in Forge (game.start {forge: true}) the same op goes to it as forge.propose, and forge.things is read again (game.status, forge.variant.read's `live`). One undo step of the document; an undo is not sent to the game. Answers the document as forge.variant.read does",
    r#"{"block?":"string (a level block, weapons; the item's own without it)","item?":"string (<group>:<path>)","marker?":"string (spawn, flag-spawn, flag-return, bomb-spawn, bomb-return, oddball-spawn, territory, hill)","at":"[x, y, z]"}"#,
    r#"{"asset":"string","things":"[{target,block,added,removed,item,piece,notes,fields}]","dirty":"boolean","open":"boolean","live":"{things,changed,error}"}"#,
    r#"{"block":"weapons","item":"weap:objects\\weapons\\rifle","at":[1,2,3]}"#,
);

const MOVE: MethodDef = def(
    m::FORGE_VARIANT_MOVE,
    "Move an entry of the open Forge map variant to `at`: an entry op setting its position. A base entry is named with its print, from the document's own entry ops or the own game's forge.things; refused with neither. Sent to the own game in Forge as forge.variant.place is",
    r#"{"target":"string (added:<op> or base:<block>:<index>)","at":"[x, y, z]"}"#,
    r#"{"asset":"string","things":"[{target,block,added,removed,item,piece,notes,fields}]","dirty":"boolean","open":"boolean","live":"{things,changed,error}"}"#,
    r#"{"target":"added:1","at":[4,5,6]}"#,
);

const DELETE: MethodDef = def(
    m::FORGE_VARIANT_DELETE,
    "Delete an entry of the open Forge map variant: an entry op removing it. A base entry needs its print, as forge.variant.move says. Sent to the own game in Forge as forge.variant.place is",
    r#"{"target":"string (added:<op> or base:<block>:<index>)"}"#,
    r#"{"asset":"string","things":"[{target,block,added,removed,item,piece,notes,fields}]","dirty":"boolean","open":"boolean","live":"{things,changed,error}"}"#,
    r#"{"target":"added:1"}"#,
);

const ROTATE: MethodDef = def(
    m::FORGE_VARIANT_ROTATE,
    "Turn an entry of the open Forge map variant to `ypr` (yaw, pitch, roll in radians): an entry op setting its rotation. A spawn or a goal takes the first angle as its facing. A base entry needs its print, as forge.variant.move says. Sent to the own game in Forge as forge.variant.place is",
    r#"{"target":"string (added:<op> or base:<block>:<index>)","ypr":"[yaw, pitch, roll]"}"#,
    r#"{"asset":"string","things":"[{target,block,added,removed,item,piece,notes,fields}]","dirty":"boolean","open":"boolean","live":"{things,changed,error}"}"#,
    r#"{"target":"added:1","ypr":[0.5,0,0]}"#,
);

const MODE: MethodDef = def(
    m::FORGE_MODE,
    "Forge mode: the open scenario edited as a map variant. With `on` true, the edits go into a map variant of the open map (the open variant of that map, else a new one) and the scenario, its BSP, geometry, lighting, tag fields, scripts, AI and raw placements are refused with `Forge mode: <reason>`; the window shows the variant. With `on` false the mode ends and the scenario is as it was, and the Forge tab closes unless the variant has unsaved edits. With no `on`, the state: whether it is on, the open variant's name and how many things it holds. The limits are forge.budget. Save with forge.variant.save, write the file with forge.export",
    r#"{"on?":"boolean"}"#,
    r#"{"on":"boolean","variant":"string|null","things":"integer"}"#,
    r#"{"on":true}"#,
);

const BUDGET: MethodDef = def(
    m::FORGE_BUDGET,
    "The open Forge variant against the limits: `budget` counts its ops, adds, spawns and goals; `blocks` is each limited block's `left` and `limit`, as the game's budget gives them; `pool` is `{known: true, used, limit}` from the paired game's `forge.capacity`, else `{known: false}` and only the blocks bind; `hidden` lists what Forge mode does not offer, each with its reason",
    "{}",
    r#"{"on":"boolean","map":"string|null","asset":"string|null","dirty":"boolean","budget":"{ops,max_ops,adds,max_adds,spawns,goals,removed}|null","pool":"{known,used?,limit?}","blocks":"[{block,left,limit,binds}]","hidden":"[{area,reason}]"}"#,
    "{}",
);

const LIVE_TOOL: MethodDef = def(
    TOOL,
    "Choose the monitor's tool in the own game running in Forge. The reply queues the same selection as the Forge Tools pane.",
    r#"{"tool":"objects|links|nav|ai"}"#,
    r#"{"queued":"boolean"}"#,
    r#"{"tool":"links"}"#,
);

const PICKER: MethodDef = def(
    m::FORGE_VARIANT_PICKER,
    "The Open variant dialog of the Forge document: with `open` true it opens (searchable, grouped by map; forge.variant.list has the same rows and shell.open {asset} picks one), with `open` false it closes. With no `open`, the state",
    r#"{"open?":"boolean"}"#,
    r#"{"open":"boolean"}"#,
    r#"{"open":true}"#,
);

const EXPORT: MethodDef = def(
    m::FORGE_EXPORT,
    "Write the open Forge map variant to `path` as a variant file (`.h2mapvariant` is added to a path with no extension). The variant must pass the map variant checks (a variant name of at most 16 characters, no ops a variant cannot hold) and the file is read back before it is kept",
    r#"{"path":"string"}"#,
    r#"{"path":"string","ops":"integer","name":"string"}"#,
    r#"{"path":"$OUT/castle.h2mapvariant"}"#,
);

const PALETTE: MethodDef = def(
    m::FORGE_PALETTE,
    "Browse the ick Forge palette of placeable tags, blockout pieces and saved prefabs. Debris and gib tags are left out. The window's palette opens on weapons; this call with no `category` answers every category",
    r#"{"category?":"weapons|vehicles|equipment|scenery|crates|machines|spawns|goals|blockout|natural|prefabs","query?":"string"}"#,
    r#"{"rows":"[{name,label,category,source,group?,path?,asset,parts?,preview?}]","total":"integer","problems":"[string]"}"#,
    r#"{"category":"weapons","query":"rifle"}"#,
);

const PREFAB_PLACE: MethodDef = def(
    m::FORGE_PREFAB_PLACE,
    "Place a saved prefab at the world position in the open Forge variant. All parts form one undo step and one proposal to the own game in Forge.",
    r#"{"name":"string","at":"[x, y, z]"}"#,
    r#"{"asset":"string","things":"[object]","dirty":"boolean"}"#,
    r#"{"name":"outpost","at":[1,2,3]}"#,
);

const PREFAB_SAVE: MethodDef = def(
    m::FORGE_PREFAB_SAVE,
    "Save the selected Forge entries as a named .h2prefab file in the data directory. `targets` selects them first. Only added entries that place a tag can be in one.",
    r#"{"name":"string","targets?":"[string] (added:<op>)"}"#,
    r#"{"name":"string","parts":"integer"}"#,
    r#"{"name":"outpost"}"#,
);

const ITEMS: MethodDef = def(
    m::FORGE_ITEMS,
    "The Forge palette, the rows of the Browser's Forge items kind: every tag of the tags tree in a group Forge places (weap, vehi, eqip, scen, bloc, mach, ctrl and the spawner collections itmc and vehc), the tags the packages that are on add in those groups, and the kit's block-out set (bloc under forge\\blockout\\). `forge` on a row is `{menu, custom, source}`: `source` is disc, package or blockout and `custom` marks an item the disc does not have. `custom: true` keeps the custom items; `map` keeps what one map holds; every word of `query` must match the path, the group, the menu, the package or `custom`. asset.where_used on a row's asset lists the map variants that place it",
    r#"{"query?":"string","map?":"string","custom?":"boolean","limit?":"integer"}"#,
    r#"{"root":"tags","rows":"[{asset,root,kind,group,path,name,origin,new,badge,packages,maps,variants,used,forge:{menu,custom,source}}]","total":"integer","custom":"integer","limit":"integer","truncated":"boolean","maps":"[string]","kinds":"[string]","problems":"[string]"}"#,
    r#"{"custom":true}"#,
);

fn run(app: &mut App, action: Action) -> Result<Vec<String>, agent_proto::RpcError> {
    app.perform(action, false).map_err(|r| match r {
        Refused::Failed(e) => err(code::REFUSED, e),
        other => super::scenario::refused(other),
    })
}

fn list(app: &mut App, p: &P) -> Reply {
    app.forge_variant_list(
        p.opt_str("query")?.unwrap_or(""),
        p.opt_usize("limit")?.unwrap_or(DEFAULT_LIMIT),
    )
    .map_err(|e| err(code::FAILED, e))
}

/// The open variant's id, or the refusal that says how to open one.
fn open_asset(app: &App) -> Result<String, agent_proto::RpcError> {
    app.forge_variants.open.as_ref().map(|o| o.asset()).ok_or_else(|| {
        err(
            code::REFUSED,
            "no Forge variant is open: shell.open {asset} opens one (forge.variant.list lists them)",
        )
    })
}

fn read(app: &mut App, p: &P) -> Reply {
    let asset = match p.opt_str("asset")? {
        Some(asset) => asset.to_owned(),
        None => open_asset(app)?,
    };
    if !asset.starts_with("forge:") && !asset.starts_with("item:") {
        return Err(err(
            code::INVALID_PARAMS,
            format!("{asset:?} is not a Forge variant (item:<package>:<n> or forge:<map>:<file>)"),
        ));
    }
    app.forge_variant_read(&asset).map_err(|e| err(code::REFUSED, e))
}

fn set(app: &mut App, p: &P) -> Reply {
    if let Some(asset) = p.opt_str("asset")? {
        let front = app.forge_variants.open.as_ref().map(|o| o.asset());
        if front.as_deref() != Some(asset) {
            run(app, Action::OpenAsset { asset: asset.to_owned(), map: None })?;
        }
    }
    open_asset(app)?;
    let target = p.str("target")?.to_owned();
    let field = p.str("field")?.to_owned();
    let end = parse_target(&target).map_err(|e| err(code::INVALID_PARAMS, e))?;
    // Null is a value here: a tag set to none.
    let raw = p
        .0
        .get("value")
        .ok_or_else(|| err(code::INVALID_PARAMS, "value is required"))?;
    if field == "games" {
        use forge_doc::{Property, games::GameSet};
        let set: GameSet = serde_json::from_value(raw.clone()).map_err(|e| err(code::INVALID_PARAMS, e.to_string()))?;
        if set.is_empty() {
            return Err(err(code::INVALID_PARAMS, "Keep at least one game type ticked"));
        }
        let property = Property::Games((set != GameSet::ALL).then_some(set));
        edit(app, ForgeAction::SetProperty { target: target.clone(), property })?;
        run(app, Action::Forge(ForgeAction::Select(Some(target))))?;
        let asset = open_asset(app)?;
        return app.forge_variant_read(&asset).map_err(|e| err(code::FAILED, e));
    }
    // The value takes the type the field has now.
    let value = {
        let open = app.forge_variants.open.as_ref().expect("checked above");
        let all = things(&open.doc);
        let now = all
            .iter()
            .find(|t| t.target == end.identity())
            .and_then(|t| t.fields.iter().find(|(name, _)| *name == field))
            .map(|(_, value)| value.clone());
        match now {
            Some(now) => value_from_json(&now, raw).map_err(|e| err(code::INVALID_PARAMS, e))?,
            None => {
                return Err(err(
                    code::REFUSED,
                    format!(
                        "the variant writes no {field:?} of {target} (forge.variant.read lists the fields it writes)"
                    ),
                ));
            }
        }
    };
    run(app, Action::Forge(ForgeAction::Set { target, field, value }))?;
    let asset = open_asset(app)?;
    app.forge_variant_read(&asset).map_err(|e| err(code::FAILED, e))
}

/// Place, move or delete: the window's own command, then the document
/// with what the own game in Forge last said of its things.
fn edit(app: &mut App, action: ForgeAction) -> Reply {
    open_asset(app)?;
    let before = app.forge_variants.open.as_ref().map(|o| o.doc.ops.len());
    let log = run(app, Action::Forge(action))?;
    if app.forge_variants.open.as_ref().map(|o| o.doc.ops.len()) == before {
        let why = log.last().cloned().unwrap_or_else(|| "the edit was refused".into());
        return Err(err(code::REFUSED, why));
    }
    let asset = open_asset(app)?;
    let mut v = app.forge_variant_read(&asset).map_err(|e| err(code::FAILED, e))?;
    let live = &app.forge_variants.live;
    v["live"] = json!({"things": live.things, "changed": live.changed(), "error": live.error});
    Ok(v)
}

fn place(app: &mut App, p: &P) -> Reply {
    if let Some(marker) = p.opt_str("marker")? {
        let at = p.vec3("at")?;
        return edit(app, ForgeAction::PlaceMarker { marker: marker.to_owned(), at });
    }
    let item = match value_from_json(&FieldValue::Tag(None), &json!(p.str("item")?)) {
        Ok(FieldValue::Tag(Some(tag))) => tag,
        Ok(_) => return Err(err(code::INVALID_PARAMS, "item is a tag (<group>:<path>)")),
        Err(e) => return Err(err(code::INVALID_PARAMS, e)),
    };
    let block = match p.opt_str("block")? {
        Some(name) => BlockKind::from_name(name)
            .ok_or_else(|| err(code::INVALID_PARAMS, format!("{name:?} is not a level block")))?,
        None => crate::app::forge_palette::tag_block(&item.group).ok_or_else(|| {
            err(code::INVALID_PARAMS, format!("a Forge map holds no {} tags: forge.palette lists what it holds", item.group))
        })?,
    };
    let at = p.vec3("at")?;
    edit(app, ForgeAction::Place { block, item, at })
}

fn move_to(app: &mut App, p: &P) -> Reply {
    let target = p.str("target")?.to_owned();
    parse_target(&target).map_err(|e| err(code::INVALID_PARAMS, e))?;
    let at = p.vec3("at")?;
    edit(app, ForgeAction::Move { target, at })
}

fn delete(app: &mut App, p: &P) -> Reply {
    let target = p.str("target")?.to_owned();
    parse_target(&target).map_err(|e| err(code::INVALID_PARAMS, e))?;
    edit(app, ForgeAction::Delete { target })
}

fn save(app: &mut App, p: &P) -> Reply {
    open_asset(app)?;
    let target = super::packages::save_target(app, p.opt_str("package")?)?;
    let path = app.save_forge_item(&target).map_err(super::packages::refuse)?;
    app.sync_tabs();
    let asset = open_asset(app)?;
    Ok(json!({
        "asset": asset,
        "saved": true,
        "dirty": app.doc_dirty(Doc::Forge),
        "edit_target": target,
        "package": target,
        "path": path,
        "log": [format!("saved {}", path.display())],
    }))
}

fn rotate(app: &mut App, p: &P) -> Reply {
    let target = p.str("target")?.to_owned();
    parse_target(&target).map_err(|e| err(code::INVALID_PARAMS, e))?;
    let ypr = p.vec3("ypr")?;
    edit(app, ForgeAction::Rotate { target, ypr })
}

fn mode(app: &mut App, p: &P) -> Reply {
    if let Some(on) = p.0.get("on") {
        let on = on.as_bool().ok_or_else(|| err(code::INVALID_PARAMS, "on is true or false"))?;
        app.forge_mode_set(on).map_err(|e| err(code::REFUSED, e))?;
    }
    Ok(app.forge_mode_json())
}

fn picker(app: &mut App, p: &P) -> Reply {
    if let Some(open) = p.0.get("open") {
        let open = open.as_bool().ok_or_else(|| err(code::INVALID_PARAMS, "open is true or false"))?;
        if open && app.forge_variants.open.is_none() {
            return Err(err(code::REFUSED, "No Forge variant is open"));
        }
        app.forge_variants.picker = open;
    }
    Ok(json!({ "open": app.forge_variants.picker }))
}

fn live_tool(app: &mut App, params: &Value) -> Reply {
    let p: ToolParams = serde_json::from_value(params.clone()).map_err(|e| err(code::INVALID_PARAMS, e.to_string()))?;
    if let Some(why) = app.forge_tool_off() {
        return Err(err(code::REFUSED, why));
    }
    run(app, Action::Forge(ForgeAction::Tool(p.tool)))?;
    Ok(json!({ "queued": true }))
}

fn export(app: &mut App, p: &P) -> Reply {
    open_asset(app)?;
    let path = app
        .forge_export(std::path::Path::new(p.str("path")?))
        .map_err(|e| err(code::REFUSED, e))?;
    let open = app.forge_variants.open.as_ref().expect("checked above");
    Ok(json!({ "path": path, "ops": open.doc.ops.len(), "name": open.doc.title }))
}

fn palette(app: &App, p: &P) -> Reply {
    app.forge_palette(p.opt_str("category")?, p.opt_str("query")?)
        .map_err(|e| err(code::REFUSED, e))
}

fn prefab_place(app: &mut App, p: &P) -> Reply {
    app.forge_prefab_place(p.str("name")?, p.vec3("at")?)
        .map_err(|e| err(code::REFUSED, e))
}

fn prefab_save(app: &mut App, p: &P) -> Reply {
    if let Some(targets) = p.get("targets").filter(|v| !v.is_null()) {
        let targets: Vec<String> =
            serde_json::from_value(targets.clone()).map_err(|_| err(code::INVALID_PARAMS, "targets is a list of targets"))?;
        if targets.is_empty() {
            return Err(err(code::INVALID_PARAMS, "targets names at least one entry"));
        }
        for target in &targets {
            parse_target(target).map_err(|e| err(code::INVALID_PARAMS, e))?;
        }
        open_asset(app)?;
        // As pressing the first and adding each of the others does.
        run(app, Action::Forge(ForgeAction::Select(None)))?;
        for target in targets {
            run(app, Action::Forge(ForgeAction::ToggleSelection(target)))?;
        }
    }
    app.forge_prefab_save(p.str("name")?).map_err(|e| err(code::REFUSED, e))
}

fn items(app: &mut App, p: &P) -> Reply {
    let custom = p.bool("custom")?;
    let mut text = p.opt_str("query")?.unwrap_or("").to_owned();
    if custom {
        // `custom` is a word every custom row matches.
        text.push_str(" custom");
    }
    let q = Query {
        root: Root::Tags,
        package: None,
        kind: Some(ITEMS_KIND.to_owned()),
        map: p.opt_str("map")?.map(str::to_owned),
        text,
        limit: p.opt_usize("limit")?.unwrap_or(DEFAULT_LIMIT),
    };
    let set = assets::read_set(&app.data_root());
    assets::forge_items(&app.tags_root(), &set, &q).map_err(|e| err(code::REFUSED, e))
}

impl Provider for ForgeVariants {
    fn methods(&self) -> Vec<MethodDef> {
        vec![LIST, READ, SET, SAVE, PLACE, MOVE, ROTATE, DELETE, MODE, BUDGET, LIVE_TOOL, PICKER, EXPORT, ITEMS, PALETTE, PREFAB_PLACE, PREFAB_SAVE]
    }

    fn call(&mut self, app: &mut App, method: &str, params: &Value) -> Option<Reply> {
        let p = P(params);
        match method {
            m::FORGE_VARIANT_LIST => Some(list(app, &p)),
            m::FORGE_VARIANT_READ => Some(read(app, &p)),
            m::FORGE_VARIANT_SET => Some(set(app, &p)),
            m::FORGE_VARIANT_SAVE => Some(save(app, &p)),
            m::FORGE_VARIANT_PLACE => Some(place(app, &p)),
            m::FORGE_VARIANT_MOVE => Some(move_to(app, &p)),
            m::FORGE_VARIANT_DELETE => Some(delete(app, &p)),
            m::FORGE_VARIANT_ROTATE => Some(rotate(app, &p)),
            m::FORGE_MODE => Some(mode(app, &p)),
            m::FORGE_BUDGET => Some(Ok(app.forge_budget_json())),
            TOOL => Some(live_tool(app, params)),
            m::FORGE_VARIANT_PICKER => Some(picker(app, &p)),
            m::FORGE_EXPORT => Some(export(app, &p)),
            m::FORGE_PALETTE => Some(palette(app, &p)),
            m::FORGE_PREFAB_PLACE => Some(prefab_place(app, &p)),
            m::FORGE_PREFAB_SAVE => Some(prefab_save(app, &p)),
            m::FORGE_ITEMS => Some(items(app, &p)),
            _ => None,
        }
    }
}
