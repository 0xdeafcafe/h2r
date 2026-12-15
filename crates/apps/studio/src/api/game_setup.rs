//! Game setup's methods (docs/apps/studio/agent-api/agent-api-extensions.md, "Game setup"):
//! `skulls.*` (the Skulls page), `campaign.*` (the Campaigns page), and
//! `firefight.*` and `siege.*` beyond `siege.layout` (the Firefight and
//! Siege tools of the open map). Each edit goes through the same functions
//! the window's controls do (`app::game_setup`), and each save writes the
//! edit target (or `package`) as the window's Save does.
use content::skull_set::KEYS;
use forge_doc::BlockKind;
use forge_doc::siege_layout::{self, Barrier};
use scenario_edit::LabelKind;
use serde_json::{Value, json};
use studio_proto::{code, method as m};

use super::{MethodDef, P, Provider, Reply, def, err};
use crate::App;
use crate::app::Action;
use crate::app::game_setup::campaign::CampaignEdit;
use crate::app::game_setup::firefight::{self as ff, FirefightEdit, Supply, SupplyKind};
use crate::app::game_setup::siege::{Side, SiegeEdit};
use crate::app::game_setup::skulls::{SkullsEdit, card_json, cards, skull_index};

pub struct GameSetup;

const METHODS: &[(&str, &str, &str, &str, &str)] = &[
    (
        m::SKULLS_LIST,
        "The Skulls page: every skull (the engine's fifteen, then our six from index 15) with its name, what it does, the level that stocks it, gold or silver, whether it is ours and whether a multiplayer game may name it, whether the open skull set turns it on, and our skulls' effect dials with their values; and the skull sets the packages that are on hold",
        "{}",
        r#"{"name":"string","dirty":"boolean","source":"{package,path}|null","on":"[string]","skulls":"[{index,key,name,effect,level,legendary,tier,ours,multiplayer,on,dials}]","sets":"[{package,path,name,on}]"}"#,
        "null",
    ),
    (
        m::SKULLS_SET,
        "Edit the open skull set: turn `skull` (its key or index) on or off, set its effect `dials` (our skulls' only: {dial key: value}, in the dial's range; a default leaves the file), or rename the set. Answers the skull's card",
        r#"{"skull?":"string (a key, or an index as text)","on?":"boolean","dials?":"object of dial key to number","name?":"string"}"#,
        r#"{"index":"integer","key":"string","on":"boolean","dials":"[{key,label,value,min,max,default}]"}"#,
        r#"{"skull":"low_gravity","on":true,"dials":{"gravity_scale":0.3}}"#,
    ),
    (
        m::SKULLS_OPEN,
        "Open the skull set at `path` of local package `package` (a `data` item, skulls/<name>.skulls.toml), or a new set with nothing on (`new`). Answers what skulls.list does",
        r#"{"package?":"string","path?":"string","new?":"boolean"}"#,
        r#"{"name":"string","skulls":"[object]"}"#,
        r#"{"new":true}"#,
    ),
    (
        m::SKULLS_SAVE,
        "Save the open skull set as a `data` item of `package` or the edit target: at its own path when it came from there, else skulls/<slug of its name>.skulls.toml. When that file holds a different set (two names can give one file), REFUSED naming it, unless `replace` chooses as the page does: true overwrites it, false saves this one as a copy under a free name (the set renamed to match). NO_TARGET with neither",
        r#"{"package?":"string","replace?":"boolean"}"#,
        r#"{"package":"string","path":"string"}"#,
        r#"{"package":"skulls-example"}"#,
    ),
    (
        m::CAMPAIGN_STATUS,
        "The Campaigns page: the open campaign (key, name, description, order), its missions in play order with each one's game, map, name, difficulty, skulls, co-op seats, start and end, whether it is dirty and why it cannot be saved yet, and the campaigns the packages that are on hold",
        "{}",
        r#"{"campaign":"object","missions":"[object]","dirty":"boolean","refusal":"string|null","campaigns":"[{package,path,key,name,missions}]"}"#,
        "null",
    ),
    (
        m::CAMPAIGN_LEVELS,
        "The levels a mission may be: every campaign level of Halo 1, 2 or 3 the sources hold, by game and map, as levels.list finds them",
        "{}",
        r#"{"levels":"[{game,map,name}]"}"#,
        "null",
    ),
    (
        m::CAMPAIGN_EDIT,
        "Edit the open campaign, in this order: `new` starts one; `info` merges the campaign's key, name, description or order; `add` puts a mission of a level ({game: halo1|halo2|halo3, map, name?, at?}) in the order; `remove` takes mission n out, kept whole for Undo Remove; `undo_remove` is the page's Undo Remove, the last removed mission back in its place with its settings and selection (REFUSED with none removed); `move` drags one ({from, to}); `mission` with `set` merges that mission's fields (difficulty easy..legendary, skulls [key], coop 1..4, start a starting location index, end a trigger volume name, name, description; null clears one). A refused edit changes nothing",
        r#"{"new?":"boolean","info?":"object","add?":"{game,map,name?,at?}","remove?":"integer","undo_remove?":"boolean","move?":"{from,to}","mission?":"integer","set?":"object"}"#,
        r#"{"campaign":"object","missions":"[object]","dirty":"boolean","refusal":"string|null"}"#,
        r#"{"new":true,"info":{"key":"mixed","name":"Mixed"},"add":{"game":"halo1","map":"a10","name":"The Pillar of Autumn"},"mission":0,"set":{"difficulty":"heroic","skulls":["iron"],"coop":2}}"#,
    ),
    (
        m::CAMPAIGN_OPEN,
        "Open the campaign at `path` (campaigns/<key>/campaign.toml) of local package `package`",
        r#"{"package":"string","path":"string"}"#,
        r#"{"campaign":"object","missions":"[object]"}"#,
        r#"{"package":"campaign-example","path":"campaigns/mixed/campaign.toml"}"#,
    ),
    (
        m::CAMPAIGN_SAVE,
        "Save the open campaign as a `data` item of `package` or the edit target, at campaigns/<key>/campaign.toml. Refused until it has a mission and validates as a campaign manifest. When a different campaign is saved under the key, REFUSED naming it, unless `replace` chooses as the page does: true overwrites it, false saves this one as a copy under a free key (<key>_2)",
        r#"{"package?":"string","replace?":"boolean"}"#,
        r#"{"package":"string","path":"string"}"#,
        r#"{"package":"campaign-example"}"#,
    ),
    (
        m::CAMPAIGN_PLAY,
        "Play the open campaign from mission `mission`: when that mission's level is the open document, start the editor's own game on it (game.start); otherwise open the level as the Open level picker does and answer started false, to be called again once it is open. The mission's difficulty, skulls and seats are answered, not yet sent: the game's start takes none of them from Studio",
        r#"{"mission":"integer"}"#,
        r#"{"mission":"object","opened":"boolean","started":"boolean","settings_sent":"boolean"}"#,
        r#"{"mission":0}"#,
    ),
    (
        m::FIREFIGHT_STATUS,
        "The Firefight tool on the open map: its wave drops (in zone order, each with the arrivals the squads aimed at it ask for), defend points (ff_base, a team each) and cover, its weapon and ammo crates, the home team, the classes the ground will have, the wave set, the wave table's round, the set's problems against the map, whether it differs from its saved variant, the editor's readiness list (`checklist`: label, done, note, and whether Save waits on it), and why the open level cannot take Firefight (`blocked`, null on a multiplayer map)",
        "{}",
        r#"{"map":"string","dirty":"boolean","home":"integer","places":"[object]","supplies":"[object]","waves":"object","problems":"[object]","checklist":"[{label,done,note,blocks}]","blocked":"string|null"}"#,
        "null",
    ),
    (
        m::FIREFIGHT_PLACE,
        "Place a Firefight mark on the open map: a wave drop (ff_drop), a defend point (ff_base, `team` 0 or 1; default the team the placed ones leave short) or cover (ff_cover), at `position` (default the camera focus) facing `facing` radians: one netgame flag with its label, as scenario.add {block: label} does",
        r#"{"label":"ff_drop|ff_base|ff_cover","position?":"[x,y,z]","facing?":"number","team?":"integer"}"#,
        r#"{"flag":"integer"}"#,
        r#"{"label":"ff_drop","position":[1,2,0]}"#,
    ),
    (
        m::FIREFIGHT_SET,
        "Set the Firefight tool's home team (0 red, 1 blue: whose base is home), the lives (`pool_start`, `per_round_bonus`), endless play (`endless`; false drops the scale and the set's skulls), how much each set grows (`scale`, 0 to 500 thousandths, endless only), the set's skulls (sets 2 to 4 of an endless definition; refused otherwise), the wave table's round, or the overlay in the World. `playtest`, after the edits, is the editor's Test my waves: the open map boots as a Forge session holding the setup as it is now, unsaved edits included, as Forge's open variant; the game's forge.waves.test then runs the set. Refused while Forge is on, while Forge's open variant has unsaved edits, or with no wave drop; answered as `playtest`, the sentence of what was booted",
        r#"{"home?":"integer","pool_start?":"integer","per_round_bonus?":"integer","endless?":"boolean","scale?":"integer","set_skulls?":"[string]","round?":"integer","overlay?":"boolean","playtest?":"boolean"}"#,
        r#"{"home":"integer","round":"integer"}"#,
        r#"{"home":1,"pool_start":12,"round":1}"#,
    ),
    (
        m::FIREFIGHT_WAVES,
        "Replace the whole wave set with `def` (a firefight definition, as the built-in sets are written), or `reset` it to Holdout. Refused, changing nothing, when the validator refuses it",
        r#"{"def?":"object","reset?":"boolean"}"#,
        r#"{"waves":"object"}"#,
        r#"{"reset":true}"#,
    ),
    (
        m::FIREFIGHT_ROUND,
        "Edit a round of the wave set: `add` one like the last at the end, `remove` round `round`, set round `round`'s `skulls`, or set the gap before wave `wave` of round `round` (`gap_ticks`, 30 a second, at most 9,000). A round has five waves, the fifth its boss: waves are not added or removed",
        r#"{"round?":"integer","add?":"boolean","remove?":"boolean","skulls?":"[string]","wave?":"integer","gap_ticks?":"integer"}"#,
        r#"{"rounds":"integer"}"#,
        r#"{"round":0,"skulls":["catch","angry"]}"#,
    ),
    (
        m::FIREFIGHT_SQUAD,
        "Edit a squad of wave `wave` of round `round` (zero-based): merge `set` (class, count {per_player, min, max}, drop edge|{prefer_zone: n}|{role: line|flank|heavy}, weapon_tier 0..3, arrival auto|foot|ship|pod|phantom|pelican: ship is the faction's ship, phantom and pelican name one whatever the faction) onto squad `squad`, add one like the wave's last when `squad` is left out, or `remove` it. Refused, changing nothing, when the validator refuses the set",
        r#"{"round":"integer","wave":"integer","squad?":"integer","set?":"object","remove?":"boolean"}"#,
        r#"{"squad":"object|null"}"#,
        r#"{"round":0,"wave":0,"squad":0,"set":{"class":"grunt","arrival":"pod"}}"#,
    ),
    (
        m::FIREFIGHT_SUPPLY,
        "A weapon or ammo crate: with no `index`, place one (`kind` weapon or ammo, `item` the item collection's tag path, `position`, `facing`); with `index`, move it to `position` or `remove` it",
        r#"{"index?":"integer","kind?":"weapon|ammo","item?":"string","position?":"[x,y,z]","facing?":"number","remove?":"boolean"}"#,
        r#"{"supplies":"[object]"}"#,
        r#"{"kind":"weapon","item":"multiplayer\\powerups\\rocket_launcher","position":[3,0,1]}"#,
    ),
    (
        m::FIREFIGHT_SAVE,
        "Save the Firefight setup as the open map's map variant in `package` or the edit target (map-variants/<map>/firefight.h2mapvariant): its marks, crates, ground recipe and wave set. Refused with no wave drop placed",
        r#"{"package?":"string"}"#,
        r#"{"package":"string","path":"string"}"#,
        r#"{"package":"firefight-example"}"#,
    ),
    (
        m::SIEGE_STATUS,
        "The Siege tool on the open map: its sites by phase, the goal (final stand), each phase's attack and defend spawn areas, the gates and the phase they open in, each with its position, the phase timeline (the final assault last), why it cannot be saved yet, whether it differs from its saved variant, the editor's readiness list (`checklist`: sites, final stand, attack and defend spawns by phase, gates, saved), why the open level cannot take Siege (`blocked`, null on a multiplayer map), and the last Walk phases (`walk`: won, outcome, stale once the layout changed, a row a phase with the flag walked, each side's spawns opened and starts, gates opened, bots sent, and the script's lines; `{refused}` when the layout could not be walked). `walk` runs Walk phases first: the siege script on the fake game over the layout as it is now, one attacker on each phase's first site and then the goal. It checks the script's reading of the labels, not the map's geometry",
        r#"{"walk?":"boolean"}"#,
        r#"{"phases":"integer","sites":"[object]","goal":"object|null","attack":"[object]","defend":"[object]","gates":"[object]","timeline":"[object]","refusal":"string|null","checklist":"[{label,done,note,blocks}]","blocked":"string|null","walk":"object|null"}"#,
        "null",
    ),
    (
        m::SIEGE_PLAN,
        "Plan from map: the Siege layout recipe over the open map as edited (as siege.layout plans it) becomes the tool's layout, to edit on the timeline",
        r#"{"attack?":"red|blue","per_side?":"integer","barriers?":"[string]"}"#,
        r#"{"phases":"integer","timeline":"[object]"}"#,
        r#"{"attack":"red","per_side":1}"#,
    ),
    (
        m::SIEGE_SET,
        "Edit the Siege layout: the timeline's `phase`; `site` {flag, phase} (phase null takes it out); `goal` a flag index (null: none); `start` {start, side attack|defend, phase} (null phase: neither side); `gate` {block scenery|crates|machines|vehicles, index, phase} (null phase: no gate); the World `overlay`",
        r#"{"phase?":"integer","site?":"{flag,phase}","goal?":"flag index, or null","start?":"{start,side,phase}","gate?":"{block,index,phase}","overlay?":"boolean"}"#,
        r#"{"phases":"integer","timeline":"[object]"}"#,
        r#"{"site":{"flag":2,"phase":0},"goal":1}"#,
    ),
    (
        m::SIEGE_SAVE,
        "Save the Siege layout as the open map's map variant in `package` or the edit target (map-variants/<map>/siege.h2mapvariant): labels on the map's own entries, as the built-in layouts are. Refused with no site, no goal or a phase with no site",
        r#"{"package?":"string"}"#,
        r#"{"package":"string","path":"string"}"#,
        r#"{"package":"siege-example"}"#,
    ),
    (
        m::VARIANTS_LIST,
        "The Game variants page: the game types a new variant can be of, the disc's built-in variants (`builtins`), the `.h2variant` files saved in the data root's game-variants folder (`files`), and the open variant: its name, game type, `dirty`, undo and redo, the `issues` the game would reject, and its settings by page, each with its `id`, title, help, `value` and the `choices` the game offers (empty without the disc: any whole number)",
        "{}",
        r#"{"open":"{name,type,dirty,can_undo,can_redo,issues,pages:[{title,settings:[{id,title,help,value,text,choices}]}]}|null","file":"string|null","note":"string|null","types":"[{key,name}]","builtins":"[{index,name,type}]","files":"[{name,file}]"}"#,
        "{}",
    ),
    (
        m::VARIANTS_OPEN,
        "Open a game variant on the Game variants page: `new` a game type's key (slayer, oddball, king, juggernaut, ctf, assault, territories) for a variant with its engine's built-in script; `builtin` a built-in variant's index or name, as a copy to edit; `file` a .h2variant path; or `close`. Exactly one. With `brief` true the answer keeps each setting's id, title, value and text and leaves out the help and choices (variants.list has them). UNSAVED when the open variant has unsaved edits, unless `discard` is true. Answers the open variant and its file",
        r#"{"new?":"string","builtin?":"integer|string","file?":"string","close?":"boolean","brief?":"boolean","discard?":"boolean"}"#,
        r#"{"open":"object|null","file":"string|null"}"#,
        r#"{"new":"slayer"}"#,
    ),
    (
        m::VARIANTS_SET,
        "Edit the open game variant: `name`, and `settings` {setting: value} where a setting is its id or its title (any case) and a value a number, true or false, or the label of one of its choices. Every change or none: a setting the variant's game type does not have or a value out of range changes nothing. One undo step per setting. Answers variants.list",
        r#"{"name?":"string","settings?":"object of setting id or title to value"}"#,
        r#"{"open":"object","file":"string|null"}"#,
        r#"{"name":"Quick slayer"}"#,
    ),
    (
        m::VARIANTS_SAVE,
        "Save the open game variant as <name>.h2variant in the data root's game-variants folder, where Custom Games, Launch and a playlist entry read it. When that file holds a different variant (two names can share a file name), it is kept and this one is saved as a copy under a free name (the variant renamed to match), unless `replace` is true. REFUSED with no variant, no name, or a setting the game would reject (the reason names it). Answers {path, name}",
        r#"{"replace?":"boolean"}"#,
        r#"{"path":"string","name":"string"}"#,
        "{}",
    ),
    (
        m::VARIANTS_USE,
        "Use the open game variant: `playlist` and `entry` (from 0) give that entry of the open playlist file its record, as playlist.entry_variant gives a script's; or `launch` saves it and starts it in Launch on the open level (as game.play {mode: launch, variant} does). Exactly one",
        r#"{"playlist?":"integer","entry?":"integer","launch?":"boolean"}"#,
        r#"{"used":"string","path?":"string"}"#,
        r#"{"playlist":0,"entry":0}"#,
    ),
    (
        m::VARIANTS_TARGET,
        "The playlist entry the open game variant is given to (variants.use with no playlist and entry gives it there): `playlist` and `entry` (from 0) pick one of `entries`, the entries of the open playlist file's playlists in use; `clear` drops the pick. Answers `target` {playlist, entry, label} or null and `entries` [{playlist, title, entry, label, what}]. REFUSED for an entry the file does not have",
        r#"{"playlist?":"integer","entry?":"integer","clear?":"boolean"}"#,
        r#"{"target":"{playlist,entry,label}|null","entries":"[{playlist,title,entry,label,what}]"}"#,
        "{}",
    ),
    (
        m::VARIANTS_PICKER,
        "A dialog of the Game variants page: `which` builtin (Start from a built-in variant; variants.open {builtin} picks one) or entry (the playlist entry to give the variant to; variants.target picks one), `open` true shows it, false closes it. With no `open` the state. Opening the entry dialog is REFUSED with no playlist file open. Answers {builtin, entry}, each whether its dialog is up",
        r#"{"which?":"builtin|entry","open?":"boolean"}"#,
        r#"{"builtin":"boolean","entry":"boolean"}"#,
        r#"{"which":"builtin","open":true}"#,
    ),
    (
        m::GAME_CONTENT_LIST,
        "Game content: one list of the game types, rules scripts (built-ins, examples and the packages' rules items), saved game variants, map variants (packages' and the game's saves) and films. Each row has a stable `id`, its kind, title, source, settings, checks (`ok` false when they fail), usage, the game type it belongs to (a starter label or a script item's asset id), its map mode and the `actions` game_content.open takes. `search` keeps rows with every word in the title, kind, source or settings; `kind` keeps one kind. Answers whether the page is shown, its selected row and the map mode it was opened for",
        r#"{"search?":"string","kind?":"game-type|script|variant|map-variant|film"}"#,
        r#"{"shown":"boolean","pick":"string|null","focus":"string|null","rows":"[{id,kind,title,source,settings,checks,ok,usage,game_type,map_mode,actions}]"}"#,
        r#"{"search":"fire"}"#,
    ),
    (
        m::GAME_CONTENT_OPEN,
        "With no `id`, show Game content in the Game setup document. With `id` (a row of game_content.list), run `action` on it (default: its first): edit-script, edit-variants or map-setup open the game type page on that lens (edit-variants on a variant also opens its file there), playtest starts it (a map mode's own test, else Launch on the open level), open hands a map variant to Forge and a film to the player. UNSAVED when it would replace a script or variant with unsaved edits, unless `discard` is true. Answers what happened and the game type page's key and lens",
        r#"{"id?":"string","action?":"edit-script|edit-variants|map-setup|playtest|open","discard?":"boolean"}"#,
        r#"{"said":"string","front":"string|null","game_type":"string|null","lens":"string"}"#,
        r#"{"id":"firefight","action":"edit-script"}"#,
    ),
    (
        m::GAME_TYPE_STATUS,
        "The game type page: the game type of the script open in the rules editor (`key` a starter label or a script item's asset id), its retail type and map mode, the lens in front, each lens's unsaved state and why its Save would be refused, the saved variants that play this game type, and a replacement waiting on Save, Discard or Cancel",
        "{}",
        r#"{"key":"string|null","title":"string","retail_type":"string|null","map_mode":"string|null","lens":"string","lenses":"[{lens,dirty,save_refused}]","variants":"[{name,file,type}]","pending_replace":"string|null"}"#,
        "null",
    ),
    (
        m::GAME_TYPE_LENS,
        "Show a lens of the game type page: script (the rules editor), variants (this game type's game variants) or map-setup (the open map's Firefight or Siege layout). Answers what game_type.status does",
        r#"{"lens":"script|variants|map-setup"}"#,
        r#"{"key":"string|null","lens":"string"}"#,
        r#"{"lens":"variants"}"#,
    ),
    (
        m::GAME_TYPE_SAVE,
        "Save one lens of the game type page, and nothing else: script to `package` or the edit target as a rules item, variants to the game-variants folder (a different variant saved under the same file is kept and this one saved as a copy under a free name, unless `replace` is true), map-setup to `package` or the edit target as the open map's map variant. REFUSED with the lens's reason (game_type.status's save_refused). Answers {lens, path} and, for script and map-setup, the package",
        r#"{"lens":"script|variants|map-setup","package?":"string","replace?":"boolean"}"#,
        r#"{"lens":"string","path":"string","package?":"string"}"#,
        r#"{"lens":"variants"}"#,
    ),
];

impl Provider for GameSetup {
    fn methods(&self) -> Vec<MethodDef> {
        METHODS.iter().map(|&(n, s, p, r, e)| def(n, s, p, r, e)).collect()
    }

    fn call(&mut self, app: &mut App, method: &str, params: &Value) -> Option<Reply> {
        let p = &P(params);
        Some(match method {
            m::SKULLS_LIST => Ok(skulls_list(app)),
            m::SKULLS_SET => skulls_set(app, p),
            m::SKULLS_OPEN => skulls_open(app, p),
            m::SKULLS_SAVE => save_as(p).and_then(|how| {
                save(app, p, |app, target| match how {
                    Some(how) => app.skulls_save_as(target, how),
                    None => app.skulls_save(target),
                })
            }),
            m::CAMPAIGN_STATUS => Ok(campaign_status(app)),
            m::CAMPAIGN_LEVELS => Ok(campaign_levels(app)),
            m::CAMPAIGN_EDIT => campaign_edit(app, p),
            m::CAMPAIGN_OPEN => campaign_open(app, p),
            m::CAMPAIGN_SAVE => save_as(p).and_then(|how| {
                save(app, p, |app, target| match how {
                    Some(how) => app.campaign_save_as(target, how),
                    None => app.campaign_save(target),
                })
            }),
            m::CAMPAIGN_PLAY => campaign_play(app, p),
            m::FIREFIGHT_STATUS => Ok(app.firefight_json()),
            m::FIREFIGHT_PLACE => firefight_place(app, p),
            m::FIREFIGHT_SET => firefight_set(app, p),
            m::FIREFIGHT_WAVES => firefight_waves(app, p),
            m::FIREFIGHT_ROUND => firefight_round(app, p),
            m::FIREFIGHT_SQUAD => firefight_squad(app, p),
            m::FIREFIGHT_SUPPLY => firefight_supply(app, p),
            m::FIREFIGHT_SAVE => save(app, p, |app, target| {
                need_map(app).map_err(|e| crate::app::package_doc::Refusal::Refused(e.message))?;
                app.firefight_save(target)
            }),
            m::SIEGE_STATUS => siege_status(app, p),
            m::SIEGE_PLAN => siege_plan(app, p),
            m::SIEGE_SET => siege_set(app, p),
            m::SIEGE_SAVE => save(app, p, |app, target| app.siege_save(target)),
            m::VARIANTS_LIST => Ok(app.variants_json()),
            m::VARIANTS_OPEN => variants_open(app, p),
            m::VARIANTS_SET => variants_set(app, p),
            m::VARIANTS_SAVE => variants_save(app, p),
            m::VARIANTS_USE => variants_use(app, p),
            m::VARIANTS_TARGET => variants_target(app, p),
            m::VARIANTS_PICKER => variants_picker(app, p),
            m::GAME_CONTENT_LIST => game_content_list(app, p),
            m::GAME_CONTENT_OPEN => game_content_open(app, p),
            m::GAME_TYPE_STATUS => Ok(app.game_type_json()),
            m::GAME_TYPE_LENS => lens_of(p).map(|lens| {
                app.game_type_lens(lens);
                app.game_type_json()
            }),
            m::GAME_TYPE_SAVE => game_type_save(app, p),
            _ => return None,
        })
    }
}

fn invalid(e: impl Into<String>) -> agent_proto::RpcError {
    err(code::INVALID_PARAMS, e.into())
}

fn refused(e: impl Into<String>) -> agent_proto::RpcError {
    err(code::REFUSED, e.into())
}

fn need_map(app: &App) -> Result<(), agent_proto::RpcError> {
    if app.session.is_open() { Ok(()) } else { Err(err(code::NO_DOCUMENT, "no map is open")) }
}

/// A save to `package` or the edit target, answered as `{package, path}`.
fn save(
    app: &mut App,
    p: &P,
    put: impl FnOnce(&mut App, &str) -> Result<String, crate::app::package_doc::Refusal>,
) -> Reply {
    let target = super::packages::save_target(app, p.opt_str("package")?)?;
    let path = put(app, &target).map_err(super::packages::refuse)?;
    Ok(json!({"package": target, "path": path}))
}

/// The choice `replace` makes for a save over a different set or
/// campaign, as the page's Replace and Save as a copy: none when it is
/// left out, and the save refuses, naming the one there.
fn save_as(p: &P) -> Result<Option<crate::app::game_setup::game_variants::SaveAs>, agent_proto::RpcError> {
    use crate::app::game_setup::game_variants::SaveAs;
    if !p.has("replace") {
        return Ok(None);
    }
    Ok(Some(if p.bool("replace")? { SaveAs::Replace } else { SaveAs::Copy }))
}

fn int(v: &Value, what: &str) -> Result<usize, agent_proto::RpcError> {
    v.as_u64().and_then(|n| usize::try_from(n).ok()).ok_or_else(|| invalid(format!("{what} is a whole number")))
}

fn phase_of(v: &Value, what: &str) -> Result<Option<i32>, agent_proto::RpcError> {
    match v {
        Value::Null => Ok(None),
        v => v.as_i64().and_then(|n| i32::try_from(n).ok()).map(Some).ok_or_else(|| invalid(format!("{what} is a whole number or null"))),
    }
}

// ---- skulls ----

fn skulls_list(app: &App) -> Value {
    let mut out = app.game_setup.skulls.json();
    out["sets"] = app
        .skull_sets()
        .into_iter()
        .map(|l| json!({"package": l.package, "path": l.path, "name": l.set.name, "on": l.set.on}))
        .collect();
    out
}

fn skulls_set(app: &mut App, p: &P) -> Reply {
    let page = &mut app.game_setup.skulls;
    if let Some(name) = p.opt_str("name")? {
        page.apply(SkullsEdit::Name(name.to_owned())).map_err(invalid)?;
    }
    let Some(text) = p.opt_str("skull")? else {
        if p.has("on") || p.has("dials") {
            return Err(invalid("on and dials name a skull: skull"));
        }
        return Ok(page.json());
    };
    let index = skull_index(text).ok_or_else(|| invalid(format!("no skull {text:?}: {}", KEYS.join(", "))))?;
    // Every change or none: a refused dial leaves the switch as it was.
    let before = page.set.clone();
    let done = (|| {
        if p.has("on") {
            page.apply(SkullsEdit::Switch { index, on: p.bool("on")? }).map_err(invalid)?;
        }
        if let Some(dials) = p.get("dials") {
            let dials = dials.as_object().ok_or_else(|| invalid("dials is an object of dial key to number"))?;
            for (key, v) in dials {
                let value = v.as_f64().ok_or_else(|| invalid(format!("{key} is a number")))? as f32;
                page.apply(SkullsEdit::Dial { skull: KEYS[index].to_owned(), key: key.clone(), value }).map_err(invalid)?;
            }
        }
        page.apply(SkullsEdit::Select(index)).map_err(invalid)
    })();
    if let Err(e) = done {
        page.set = before;
        return Err(e);
    }
    let card = &cards(&page.set)[index];
    Ok(card_json(&page.set, card))
}

fn skulls_open(app: &mut App, p: &P) -> Reply {
    if p.bool("new")? {
        app.game_setup.skulls.apply(SkullsEdit::New).map_err(invalid)?;
    } else {
        let (package, path) = (p.str("package")?, p.str("path")?);
        app.skulls_open(package, path).map_err(super::packages::refuse)?;
    }
    app.dispatch(Action::OpenPage("skulls".into()));
    Ok(skulls_list(app))
}

// ---- game variants ----

/// Brings the page to the front, as the window's menu does, and answers the
/// open variant (not the page's lists: variants.list has those).
fn variants_shown(app: &mut App) -> Reply {
    app.dispatch(Action::OpenPage("game-variants".into()));
    Ok(app.variants_opened_json())
}

fn variants_open(app: &mut App, p: &P) -> Reply {
    use crate::app::game_setup::game_variants::{VariantsEdit, type_of};
    let asked = ["new", "builtin", "file", "close"].iter().filter(|k| p.has(k)).count();
    if asked != 1 {
        return Err(invalid("give one of new, builtin, file or close"));
    }
    let edit = if let Some(key) = p.opt_str("new")? {
        VariantsEdit::New(type_of(key).ok_or_else(|| invalid(format!("no game type {key:?}: slayer, oddball, king, juggernaut, ctf, assault or territories")))?)
    } else if let Some(v) = p.get("builtin") {
        let at = match v {
            Value::String(name) => {
                app.variants_editor()
                    .builtins()
                    .iter()
                    .position(|b| variants::panel::strip_icon(&b.name()).eq_ignore_ascii_case(name.trim()))
                    .ok_or_else(|| invalid(format!("the disc lists no built-in variant {name:?}: variants.list's builtins")))?
            }
            v => int(v, "builtin")?,
        };
        VariantsEdit::Builtin(at)
    } else if let Some(file) = p.opt_str("file")? {
        VariantsEdit::File(file.into())
    } else {
        VariantsEdit::Close
    };
    // A changed variant is never dropped quietly: UNSAVED unless `discard`.
    if p.bool("discard")? {
        app.variants_apply_now(edit).map_err(refused)?;
    } else if app.game_setup.variants.dirty() {
        return Err(err(code::UNSAVED, "the open game variant has unsaved edits: variants.save it, or pass discard: true"));
    } else {
        app.variants_apply(edit).map_err(refused)?;
    }
    let mut shown = variants_shown(app)?;
    if p.bool("brief")? {
        shown["open"] = brief_variant(&shown["open"]);
    }
    Ok(shown)
}

/// An open variant as `variants.open {brief: true}` answers it: the page
/// titles and each setting's id, title, value and text, without the help
/// and choices that make the full answer tens of kilobytes.
pub(crate) fn brief_variant(open: &Value) -> Value {
    if open.is_null() {
        return Value::Null;
    }
    let pages: Vec<Value> = open["pages"]
        .as_array()
        .into_iter()
        .flatten()
        .map(|page| {
            let settings: Vec<Value> = page["settings"]
                .as_array()
                .into_iter()
                .flatten()
                .map(|s| json!({"id": s["id"], "title": s["title"], "value": s["value"], "text": s["text"]}))
                .collect();
            json!({"title": page["title"], "settings": settings})
        })
        .collect();
    let mut brief = open.clone();
    brief["pages"] = Value::Array(pages);
    brief
}

/// The setting a key names: its id as text, or its title in any case.
fn setting_of(schema: &variants::Schema, key: &str) -> Option<variants::SettingId> {
    if let Ok(n) = key.trim().parse::<u32>() {
        return schema.settings.keys().copied().find(|id| id.0 == n);
    }
    schema.settings.values().find(|d| d.title.eq_ignore_ascii_case(key.trim())).map(|d| d.id)
}

fn variants_set(app: &mut App, p: &P) -> Reply {
    use crate::app::game_setup::game_variants::VariantsEdit;
    let editor = app.variants_editor();
    let current = editor.current().ok_or_else(|| refused("no game variant is open: variants.open"))?;
    let ty = current.game_type();
    // Every change or none: resolve and try each on a copy first.
    let mut trial = current.clone();
    let mut sets = Vec::new();
    if let Some(settings) = p.get("settings") {
        let settings = settings.as_object().ok_or_else(|| invalid("settings is an object of setting to value"))?;
        for (key, v) in settings {
            let id = setting_of(editor.schema(), key).ok_or_else(|| invalid(format!("no setting {key:?}: variants.list's pages")))?;
            if !editor.schema().pages_for(ty).iter().any(|page| page.settings.contains(&id)) {
                return Err(refused(format!("{key} is not a setting of {}", ty.label())));
            }
            let value = match v {
                Value::Bool(b) => i32::from(*b),
                Value::Number(n) => n.as_i64().and_then(|n| i32::try_from(n).ok()).ok_or_else(|| invalid(format!("{key} is a whole number")))?,
                Value::String(label) => editor
                    .schema()
                    .settings
                    .get(&id)
                    .and_then(|d| d.choices.iter().find(|c| c.label.eq_ignore_ascii_case(label.trim())))
                    .map(|c| c.value)
                    .ok_or_else(|| invalid(format!("{label:?} is not one of the choices of {key}")))?,
                _ => return Err(invalid(format!("{key} is a number, true or false, or a choice's label"))),
            };
            trial.set(id, value).map_err(|e| refused(format!("{key}: {e}")))?;
            sets.push((id, value));
        }
    }
    let name = p.opt_str("name")?;
    if let Some(name) = name {
        trial.set_name(name).map_err(|e| refused(e.to_string()))?;
    }
    if let Some(name) = name {
        app.variants_apply(VariantsEdit::Name(name.to_owned())).map_err(refused)?;
    }
    for (id, value) in sets {
        app.variants_apply(VariantsEdit::Set { id, value }).map_err(refused)?;
    }
    variants_shown(app)
}

fn variants_save(app: &mut App, p: &P) -> Reply {
    use crate::app::game_setup::game_variants::SaveAs;
    let how = if p.bool("replace")? { SaveAs::Replace } else { SaveAs::Copy };
    let path = app.variants_save_as(how).map_err(refused)?;
    let name = app.variants_editor().current().map(|v| v.name()).unwrap_or_default();
    Ok(json!({"path": path.display().to_string(), "name": name}))
}

fn variants_target(app: &mut App, p: &P) -> Reply {
    use crate::app::game_setup::game_variants::VariantsEdit;
    if p.has("clear") && p.bool("clear")? {
        if p.has("playlist") || p.has("entry") {
            return Err(invalid("clear and playlist/entry are alternatives"));
        }
        app.variants_apply(VariantsEdit::Target(None)).map_err(refused)?;
    } else if p.has("playlist") || p.has("entry") {
        let at = (p.usize("playlist")?, p.usize("entry")?);
        app.variants_apply(VariantsEdit::Target(Some(at))).map_err(refused)?;
    }
    Ok(app.variants_target_json())
}

fn variants_picker(app: &mut App, p: &P) -> Reply {
    use crate::app::game_setup::game_variants::{Picker, VariantsEdit};
    if p.has("open") {
        let which = match p.str("which")? {
            "builtin" => Picker::Builtin,
            "entry" => Picker::Entry,
            other => return Err(invalid(format!("which is builtin or entry, not {other:?}"))),
        };
        app.variants_apply(VariantsEdit::Picker(which, p.bool("open")?)).map_err(refused)?;
    }
    Ok(app.variants_picker_json())
}

fn variants_use(app: &mut App, p: &P) -> Reply {
    if p.bool("launch")? {
        if p.has("playlist") || p.has("entry") {
            return Err(invalid("launch and playlist/entry are alternatives"));
        }
        let path = app.variants_launch().map_err(refused)?;
        return Ok(json!({"used": "launch", "path": path.display().to_string()}));
    }
    let (playlist, entry) = if p.has("playlist") || p.has("entry") {
        (p.usize("playlist")?, p.usize("entry")?)
    } else {
        // The entry picked, wherever moves have put it since.
        app.variants_target().ok_or_else(|| invalid("give playlist and entry, launch, or pick an entry with variants.target"))?
    };
    app.variants_use(playlist, entry).map_err(refused)?;
    Ok(json!({"used": format!("playlist {playlist} entry {entry}")}))
}

// ---- campaigns ----

fn campaign_status(app: &App) -> Value {
    let mut out = app.game_setup.campaign.json();
    out["campaigns"] = app
        .campaigns()
        .into_iter()
        .map(|(package, path, c)| {
            json!({"package": package, "path": path, "key": c.campaign.key, "name": c.campaign.name, "missions": c.levels.len()})
        })
        .collect();
    out
}

fn campaign_levels(app: &App) -> Value {
    let levels: Vec<Value> =
        app.campaign_levels().into_iter().map(|l| json!({"game": l.game, "map": l.map, "name": l.name})).collect();
    json!({"levels": levels})
}

fn campaign_edit(app: &mut App, p: &P) -> Reply {
    let mut edits = Vec::new();
    if p.bool("new")? {
        edits.push(CampaignEdit::New);
    }
    if let Some(info) = p.get("info") {
        edits.push(CampaignEdit::Info(info.clone()));
    }
    if let Some(add) = p.get("add") {
        let field = |k: &str| add[k].as_str().map(str::to_owned);
        let game = field("game").ok_or_else(|| invalid("add.game: halo1, halo2 or halo3"))?;
        let map = field("map").ok_or_else(|| invalid("add.map: the level's map name"))?;
        let name = field("name").unwrap_or_else(|| map.clone());
        let at = match &add["at"] {
            Value::Null => None,
            v => Some(int(v, "add.at")?),
        };
        edits.push(CampaignEdit::Add { game, map, name, at });
    }
    if let Some(n) = p.opt_usize("remove")? {
        edits.push(CampaignEdit::Remove(n));
    }
    if p.bool("undo_remove")? {
        edits.push(CampaignEdit::UndoRemove);
    }
    if let Some(mv) = p.get("move") {
        edits.push(CampaignEdit::Move { from: int(&mv["from"], "move.from")?, to: int(&mv["to"], "move.to")? });
    }
    match (p.opt_usize("mission")?, p.get("set")) {
        (Some(index), Some(set)) => edits.push(CampaignEdit::Set { index, set: set.clone() }),
        (Some(index), None) => edits.push(CampaignEdit::Select(Some(index))),
        (None, Some(_)) => return Err(invalid("set names its mission: mission")),
        (None, None) => {}
    }
    // All the edits or none.
    let before = app.game_setup.campaign.clone();
    for e in edits {
        if let Err(why) = app.game_setup.campaign.apply(e) {
            app.game_setup.campaign = before;
            return Err(refused(why));
        }
    }
    app.dispatch(Action::OpenPage("campaigns".into()));
    Ok(app.game_setup.campaign.json())
}

fn campaign_open(app: &mut App, p: &P) -> Reply {
    app.campaign_open(p.str("package")?, p.str("path")?).map_err(super::packages::refuse)?;
    app.dispatch(Action::OpenPage("campaigns".into()));
    Ok(app.game_setup.campaign.json())
}

fn campaign_play(app: &mut App, p: &P) -> Reply {
    let n = p.usize("mission")?;
    if n >= app.game_setup.campaign.missions.len() {
        return Err(invalid(format!("no mission {n}")));
    }
    let played = app.campaign_play(n).map_err(refused)?;
    let mission = serde_json::to_value(&played.mission).unwrap_or(Value::Null);
    Ok(json!({"mission": mission, "opened": true, "started": played.started, "settings_sent": false}))
}

// ---- Firefight ----

fn ff_edit(app: &mut App, edit: FirefightEdit) -> Result<(), agent_proto::RpcError> {
    need_map(app)?;
    app.firefight_edit(edit).map_err(refused)
}

fn skulls_of(v: &Value) -> Result<Vec<firefight::Skull>, agent_proto::RpcError> {
    v.as_array()
        .ok_or_else(|| invalid("skulls is a list of skull words"))?
        .iter()
        .map(|s| ff::skull_of(s.as_str().unwrap_or_default()).map_err(invalid))
        .collect()
}

fn firefight_place(app: &mut App, p: &P) -> Reply {
    need_map(app)?;
    let text = p.str("label")?;
    let kind = LabelKind::of(text)
        .filter(|k| matches!(k, LabelKind::Drop | LabelKind::Base | LabelKind::Cover))
        .ok_or_else(|| invalid(format!("label: ff_drop, ff_base or ff_cover (not {text:?})")))?;
    let s = app.session.scenario().ok_or_else(|| err(code::NO_DOCUMENT, "no map is open"))?;
    let (short, _) = crate::app::ground::next_team_phase(s, kind);
    let team = match p.opt_u64("team")? {
        None => short,
        Some(t @ 0..=1) => t as u8,
        Some(_) => return Err(invalid("team: 0 (red) or 1 (blue)")),
    };
    let flag = s.block(BlockKind::NetgameFlags).len();
    if let Some(why) = app.session.add_refusal(BlockKind::NetgameFlags) {
        return Err(refused(format!("{text}: {why}")));
    }
    let at = p.opt_vec3("position")?.unwrap_or(app.session.camera().target);
    let facing = p.opt_f32("facing")?.unwrap_or(0.0);
    app.perform(Action::PlaceLabelAt { kind, at, facing, team, phase: 0 }, false).map_err(super::scenario::refused)?;
    Ok(json!({"flag": flag}))
}

fn firefight_set(app: &mut App, p: &P) -> Reply {
    need_map(app)?;
    let before = app.firefight_tool().clone();
    let done = (|| {
        if let Some(h) = p.opt_u64("home")? {
            ff_edit(app, FirefightEdit::Home(u8::try_from(h).unwrap_or(u8::MAX)))?;
        }
        let endless = if p.has("endless") { Some(p.bool("endless")?) } else { None };
        let scale = p.opt_u64("scale")?.map(|n| u16::try_from(n).unwrap_or(u16::MAX));
        if endless.is_some() || scale.is_some() {
            ff_edit(app, FirefightEdit::SetRules { endless, scale })?;
        }
        let pool = p.opt_u64("pool_start")?.map(|n| u16::try_from(n).unwrap_or(u16::MAX));
        let bonus = p.opt_u64("per_round_bonus")?.map(|n| u16::try_from(n).unwrap_or(u16::MAX));
        if pool.is_some() || bonus.is_some() {
            ff_edit(app, FirefightEdit::Lives { pool_start: pool, per_round_bonus: bonus })?;
        }
        if let Some(v) = p.get("set_skulls") {
            ff_edit(app, FirefightEdit::SetSkulls(skulls_of(v)?))?;
        }
        if let Some(r) = p.opt_usize("round")? {
            ff_edit(app, FirefightEdit::Round(r))?;
        }
        if p.has("overlay") {
            ff_edit(app, FirefightEdit::Overlay(p.bool("overlay")?))?;
        }
        Ok::<(), agent_proto::RpcError>(())
    })();
    if let Err(e) = done {
        app.game_setup.firefight = before;
        return Err(e);
    }
    // After the edits, so the test boots them.
    let booted = if p.bool("playtest")? { Some(app.firefight_playtest().map_err(refused)?) } else { None };
    let t = app.firefight_tool();
    Ok(json!({
        "home": t.home, "round": t.round, "lives": t.waves.lives, "set_skulls": t.waves.set.skulls,
        "endless": t.waves.set.endless, "scale": t.waves.set.scale, "playtest": booted,
    }))
}

fn firefight_waves(app: &mut App, p: &P) -> Reply {
    if p.bool("reset")? {
        ff_edit(app, FirefightEdit::ResetWaves)?;
    } else if let Some(def) = p.get("def") {
        let def: firefight::Def = serde_json::from_value(def.clone()).map_err(|e| invalid(format!("def: {e}")))?;
        ff_edit(app, FirefightEdit::Waves(Box::new(def)))?;
    } else {
        need_map(app)?;
    }
    Ok(json!({"waves": app.firefight_tool().waves}))
}

fn firefight_round(app: &mut App, p: &P) -> Reply {
    let round = p.opt_usize("round")?;
    if p.bool("add")? {
        ff_edit(app, FirefightEdit::AddRound)?;
    } else if p.bool("remove")? {
        let r = round.ok_or_else(|| invalid("remove names its round: round"))?;
        ff_edit(app, FirefightEdit::RemoveRound(r))?;
    } else if let Some(wave) = p.opt_usize("wave")? {
        let r = round.ok_or_else(|| invalid("a wave names its round: round"))?;
        let gap = p.u64("gap_ticks")?;
        ff_edit(app, FirefightEdit::WaveGap { round: r, wave, gap_ticks: u32::try_from(gap).unwrap_or(u32::MAX) })?;
    } else if let Some(v) = p.get("skulls") {
        let r = round.ok_or_else(|| invalid("skulls name their round: round"))?;
        ff_edit(app, FirefightEdit::RoundSkulls { round: r, skulls: skulls_of(v)? })?;
    } else if let Some(r) = round {
        ff_edit(app, FirefightEdit::Round(r))?;
    } else {
        need_map(app)?;
    }
    let t = app.firefight_tool();
    Ok(json!({"rounds": t.waves.rounds.len(), "round": t.round}))
}

fn firefight_squad(app: &mut App, p: &P) -> Reply {
    let (round, wave) = (p.usize("round")?, p.usize("wave")?);
    let squad = p.opt_usize("squad")?;
    if p.bool("remove")? {
        let s = squad.ok_or_else(|| invalid("remove names its squad: squad"))?;
        ff_edit(app, FirefightEdit::RemoveSquad { round, wave, squad: s })?;
        return Ok(json!({"squad": Value::Null}));
    }
    let set = p.get("set").cloned().unwrap_or_else(|| json!({}));
    ff_edit(app, FirefightEdit::Squad { round, wave, squad, set })?;
    let t = app.firefight_tool();
    let w = &t.waves.rounds[round].waves[wave];
    let s = squad.unwrap_or(w.squads.len() - 1);
    Ok(json!({"squad": w.squads[s], "index": s}))
}

fn firefight_supply(app: &mut App, p: &P) -> Reply {
    need_map(app)?;
    match p.opt_usize("index")? {
        Some(index) if p.bool("remove")? => ff_edit(app, FirefightEdit::RemoveSupply(index))?,
        Some(index) => {
            let at = p.vec3("position")?;
            ff_edit(app, FirefightEdit::MoveSupply { index, at, facing: p.opt_f32("facing")? })?;
        }
        None => {
            let kind = p.str("kind")?;
            let kind = SupplyKind::of(kind).ok_or_else(|| invalid(format!("kind: weapon or ammo (not {kind:?})")))?;
            let item = p.str("item")?.to_owned();
            let at = p.opt_vec3("position")?.unwrap_or(app.session.camera().target);
            let facing = p.opt_f32("facing")?.unwrap_or(0.0);
            ff_edit(app, FirefightEdit::AddSupply(Supply { kind, item, at, facing }))?;
        }
    }
    let t = app.firefight_tool();
    let supplies: Vec<Value> = t
        .supplies
        .iter()
        .map(|s| json!({"kind": s.kind.word(), "item": s.item, "position": s.at, "facing": s.facing}))
        .collect();
    Ok(json!({"supplies": supplies}))
}

// ---- Siege ----

fn siege_plan(app: &mut App, p: &P) -> Reply {
    need_map(app)?;
    let mut recipe = siege_layout::Recipe::default();
    match p.opt_str("attack")? {
        None | Some("red") => {}
        Some("blue") => recipe.attack_team = 1,
        Some(other) => return Err(invalid(format!("attack is red or blue, not {other:?}"))),
    }
    if let Some(n) = p.opt_usize("per_side")? {
        recipe.per_side = n;
    }
    if let Some(list) = p.get("barriers") {
        let list = list.as_array().ok_or_else(|| invalid("barriers is a list of <block>:<index>=<phase>"))?;
        for b in list {
            let text = b.as_str().ok_or_else(|| invalid("barriers is a list of strings"))?;
            recipe.barriers.push(Barrier::parse(text).map_err(invalid)?);
        }
    }
    app.siege_plan(&recipe).map_err(refused)?;
    Ok(app.siege_json())
}

/// `siege.status`, after **Walk phases** with `walk`: a walk the layout
/// refuses is answered as `walk.refused`, not as an error.
fn siege_status(app: &mut App, p: &P) -> Reply {
    need_map(app)?;
    if p.bool("walk")? {
        let _ = app.siege_walk();
    }
    Ok(app.siege_json())
}

fn siege_set(app: &mut App, p: &P) -> Reply {
    need_map(app)?;
    let mut edits = Vec::new();
    if let Some(n) = p.get("phase") {
        edits.push(SiegeEdit::Phase(phase_of(n, "phase")?.ok_or_else(|| invalid("phase is a whole number"))?));
    }
    if let Some(site) = p.get("site") {
        let flag = int(&site["flag"], "site.flag")? as u32;
        edits.push(SiegeEdit::Site { flag, phase: phase_of(&site["phase"], "site.phase")? });
    }
    if let Some(goal) = p.get("goal") {
        let flag = match goal {
            Value::Null => None,
            v => Some(int(v, "goal")? as u32),
        };
        edits.push(SiegeEdit::Goal(flag));
    }
    if let Some(start) = p.get("start") {
        let index = int(&start["start"], "start.start")? as u32;
        let side = start["side"].as_str().and_then(Side::of).ok_or_else(|| invalid("start.side: attack or defend"))?;
        edits.push(SiegeEdit::Start { start: index, side, phase: phase_of(&start["phase"], "start.phase")? });
    }
    if let Some(gate) = p.get("gate") {
        let name = gate["block"].as_str().unwrap_or_default();
        let block = forge_doc::SOLID_BLOCKS
            .into_iter()
            .find(|b| b.name() == name)
            .ok_or_else(|| invalid(format!("gate.block: scenery, crates, machines or vehicles (not {name:?})")))?;
        let index = int(&gate["index"], "gate.index")? as u32;
        edits.push(SiegeEdit::Barrier { block, index, phase: phase_of(&gate["phase"], "gate.phase")? });
    }
    if p.has("overlay") {
        edits.push(SiegeEdit::Overlay(p.bool("overlay")?));
    }
    let count = |app: &App, kind: BlockKind| app.session.scenario().map_or(0, |s| s.block(kind).len());
    let before = app.siege_tool().clone();
    for e in edits {
        // An entry the map does not have is refused here; the window only
        // offers the map's own.
        let named = match &e {
            SiegeEdit::Site { flag, .. } | SiegeEdit::Goal(Some(flag)) => Some((BlockKind::NetgameFlags, *flag)),
            SiegeEdit::Start { start, .. } => Some((BlockKind::StartingLocations, *start)),
            SiegeEdit::Barrier { block, index, .. } => Some((*block, *index)),
            _ => None,
        };
        if let Some((kind, i)) = named
            && i as usize >= count(app, kind)
        {
            app.game_setup.siege = before;
            return Err(invalid(format!("the map has no {} {i}", kind.name())));
        }
        if let Err(why) = app.siege_tool().apply(e) {
            app.game_setup.siege = before;
            return Err(refused(why));
        }
    }
    Ok(app.siege_json())
}

// ---- game content and the game type page ----

fn lens_of(p: &P) -> Result<crate::app::game_setup::game_type::Lens, agent_proto::RpcError> {
    use crate::app::game_setup::game_type::Lens;
    let word = p.str("lens")?;
    Lens::of(word).ok_or_else(|| invalid(format!("no lens {word:?}: script, variants or map-setup")))
}

fn game_content_list(app: &mut App, p: &P) -> Reply {
    use crate::app::game_setup::game_content::RowKind;
    let kind = match p.opt_str("kind")? {
        Some(word) => Some(
            RowKind::of(word).ok_or_else(|| invalid(format!("no kind {word:?}: game-type, script, variant, map-variant or film")))?,
        ),
        None => None,
    };
    let search = p.opt_str("search")?.unwrap_or("").to_owned();
    Ok(app.game_content_json(&search, kind))
}

fn game_content_open(app: &mut App, p: &P) -> Reply {
    use crate::app::game_setup::SetupAction;
    use crate::app::game_setup::game_content::RowAction;
    let Some(id) = p.opt_str("id")? else {
        app.dispatch(Action::GameSetup(SetupAction::Hub(true)));
        return Ok(json!({"said": "Game content is shown", "front": app.front_doc().map(|d| app.doc_id(d)), "game_type": app.game_type_key(), "lens": app.game_setup.game_type.lens.word()}));
    };
    let id = id.to_owned();
    let row = app
        .game_content_rows()
        .into_iter()
        .find(|r| r.id == id)
        .ok_or_else(|| invalid(format!("no row {id:?}: game_content.list lists them")))?;
    let act = match p.opt_str("action")? {
        Some(word) => RowAction::of(word)
            .ok_or_else(|| invalid(format!("no action {word:?}: edit-script, edit-variants, map-setup, playtest or open")))?,
        None => *row.actions.first().ok_or_else(|| refused(format!("{} has no action", row.title)))?,
    };
    let discard = p.bool("discard")?;
    if !discard && let Some(what) = app.game_content_replaces(&row, act) {
        return Err(err(code::UNSAVED, format!("{what}: save it, or pass discard: true")));
    }
    let said = app.game_content_open(&id, act, discard).map_err(refused)?;
    Ok(json!({
        "said": said,
        "front": app.front_doc().map(|d| app.doc_id(d)),
        "game_type": app.game_type_key(),
        "lens": app.game_setup.game_type.lens.word(),
    }))
}

fn game_type_save(app: &mut App, p: &P) -> Reply {
    use crate::app::game_setup::game_type::Lens;
    use crate::app::game_setup::game_variants::SaveAs;
    use crate::app::game_setup::MapMode;
    let lens = lens_of(p)?;
    if let Some(why) = app.game_type_save_refusal(lens) {
        return Err(refused(why));
    }
    let mut out = match lens {
        Lens::Script => save(app, p, |app, target| app.save_rules_item(target).map(|path| path.display().to_string()))?,
        Lens::Variants => {
            let how = if p.bool("replace")? { SaveAs::Replace } else { SaveAs::Copy };
            let path = app.variants_save_as(how).map_err(refused)?;
            json!({"path": path.display().to_string()})
        }
        Lens::MapSetup => match app.game_type_info().map_mode {
            Some(MapMode::Firefight) => save(app, p, |app, target| app.firefight_save(target))?,
            Some(MapMode::Siege) => save(app, p, |app, target| app.siege_save(target))?,
            None => unreachable!("refused above: no map setup"),
        },
    };
    out["lens"] = json!(lens.word());
    app.game_setup.rows = None;
    Ok(out)
}
