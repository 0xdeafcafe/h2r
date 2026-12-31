//! Game setup's methods (docs/apps/studio/agent-api/agent-api-extensions.md, "Game setup"):
//! `skulls.*` (the Skulls page), `campaign.*` (the Campaigns page), and
//! `firefight.*` and `siege.*` beyond `siege.layout` (the Firefight and
//! Siege tools of the open map), `game_content.*` (Game content) and
//! `game_type.*` (the game type page and its presets). Each edit goes through the same functions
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

const METHODS: &[MethodDef] = &[
    def(
        m::SKULLS_LIST,
        "The Skulls page: every skull (the engine's fifteen, then our six from index 15) with its name, what it does, the level that stocks it, gold or silver, whether it is ours and whether a multiplayer game may name it, whether the open skull set turns it on, and our skulls' effect dials with their values; and the skull sets the packages that are on hold",
        "{}",
        r#"{"name":"string","dirty":"boolean","source":"{package,path}|null","on":"[string]","skulls":"[{index,key,name,effect,level,legendary,tier,ours,multiplayer,on,dials}]","sets":"[{package,path,name,on}]"}"#,
        "null",
    ),
    def(
        m::SKULLS_SET,
        "Edit the open skull set: turn `skull` (its key or index) on or off, set its effect `dials` (our skulls' only: {dial key: value}, in the dial's range; a default leaves the file), or rename the set. Answers the skull's card",
        r#"{"skull?":"string (a key, or an index as text)","on?":"boolean","dials?":"object of dial key to number","name?":"string"}"#,
        r#"{"index":"integer","key":"string","on":"boolean","dials":"[{key,label,value,min,max,default}]"}"#,
        r#"{"skull":"low_gravity","on":true,"dials":{"gravity_scale":0.3}}"#,
    ),
    def(
        m::SKULLS_OPEN,
        "Open the skull set at `path` of local package `package` (a `data` item, skulls/<name>.skulls.toml), or a new set with nothing on (`new`). Answers what skulls.list does",
        r#"{"package?":"string","path?":"string","new?":"boolean"}"#,
        r#"{"name":"string","skulls":"[object]"}"#,
        r#"{"new":true}"#,
    ),
    def(
        m::SKULLS_SAVE,
        "Save the open skull set as a `data` item of `package` or the edit target: at its own path when it came from there, else skulls/<slug of its name>.skulls.toml. When that file holds a different set (two names can give one file), REFUSED naming it, unless `replace` chooses as the page does: true overwrites it, false saves this one as a copy under a free name (the set renamed to match). With neither, Unsorted (`scratch`)",
        r#"{"package?":"string","replace?":"boolean"}"#,
        r#"{"package":"string","path":"string"}"#,
        r#"{"package":"skulls-example"}"#,
    ),
    def(
        m::CAMPAIGN_STATUS,
        "The Campaigns page: the open campaign (key, name, description, order), its missions in play order with each one's game, map, name, difficulty, skulls, co-op seats, start and end, whether it is dirty and why it cannot be saved yet, and the campaigns the packages that are on hold",
        "{}",
        r#"{"campaign":"object","missions":"[object]","dirty":"boolean","refusal":"string|null","campaigns":"[{package,path,key,name,missions}]"}"#,
        "null",
    ),
    def(
        m::CAMPAIGN_LEVELS,
        "The levels a mission may be: every campaign level of Halo 1, 2 or 3 in the catalogue a level opens from (the scanned folder and the disc or map opened by hand), by game and map, with its state (ready, needs import, importing, unsupported or missing) and why it does not open",
        "{}",
        r#"{"levels":"[{game,map,name,state,why}]"}"#,
        "null",
    ),
    def(
        m::CAMPAIGN_EDIT,
        "Edit the open campaign, in this order: `new` starts one; `info` merges the campaign's key, name, description or order; `add` puts a mission of a level ({game: halo1|halo2|halo3, map, name?, at?}) in the order; `remove` takes mission n out, kept whole for Undo Remove; `undo_remove` is the page's Undo Remove, the last removed mission back in its place with its settings and selection (REFUSED with none removed); `move` drags one ({from, to}); `mission` with `set` merges that mission's fields (difficulty easy..legendary, skulls [key], coop 1..4, start a starting location index, end a trigger volume name, name, description; null clears one). A refused edit changes nothing",
        r#"{"new?":"boolean","info?":"object","add?":"{game,map,name?,at?}","remove?":"integer","undo_remove?":"boolean","move?":"{from,to}","mission?":"integer","set?":"object"}"#,
        r#"{"campaign":"object","missions":"[object]","dirty":"boolean","refusal":"string|null"}"#,
        r#"{"new":true,"info":{"key":"mixed","name":"Mixed"},"add":{"game":"halo1","map":"a10","name":"The Pillar of Autumn"},"mission":0,"set":{"difficulty":"heroic","skulls":["iron"],"coop":2}}"#,
    ),
    def(
        m::CAMPAIGN_OPEN,
        "Open the campaign at `path` (campaigns/<key>/campaign.toml) of local package `package`",
        r#"{"package":"string","path":"string"}"#,
        r#"{"campaign":"object","missions":"[object]"}"#,
        r#"{"package":"campaign-example","path":"campaigns/mixed/campaign.toml"}"#,
    ),
    def(
        m::CAMPAIGN_SAVE,
        "Save the open campaign as a `data` item of `package` or the edit target, at campaigns/<key>/campaign.toml. Refused until it has a mission and validates as a campaign manifest. When a different campaign is saved under the key, REFUSED naming it, unless `replace` chooses as the page does: true overwrites it, false saves this one as a copy under a free key (<key>_2)",
        r#"{"package?":"string","replace?":"boolean"}"#,
        r#"{"package":"string","path":"string"}"#,
        r#"{"package":"campaign-example"}"#,
    ),
    def(
        m::CAMPAIGN_PLAY,
        "Play the open campaign from mission `mission`: when that mission's level is the open document, start the editor's own game on it with the mission's difficulty, skulls, start and end, as the open campaign has them; otherwise open the level as the Open level picker does and answer started false, to be called again once it is open. `settings_sent` is true when the game was started. Where Play goes to a device (`device.target`) it is sent there, and `on` is what that device is called. Co-op seats count in a lobby, and this game has one player",
        r#"{"mission":"integer"}"#,
        r#"{"mission":"object","opened":"boolean","started":"boolean","settings_sent":"boolean","on":"string|null"}"#,
        r#"{"mission":0}"#,
    ),
    def(
        m::FIREFIGHT_STATUS,
        "The Firefight tool on the open map: its wave drops (in zone order, each with the arrivals the squads aimed at it ask for), defend points (ff_base, a team each) and cover, its weapon and ammo crates, the home team, the classes the ground will have, the wave set, the wave table's round, the set's problems against the map, whether it differs from its saved variant, the editor's readiness list (`checklist`: label, done, note, and whether Save waits on it), and why the open level cannot take Firefight (`blocked`, null on a multiplayer map)",
        "{}",
        r#"{"map":"string","dirty":"boolean","home":"integer","places":"[object]","supplies":"[object]","waves":"object","problems":"[object]","checklist":"[{label,done,note,blocks}]","blocked":"string|null"}"#,
        "null",
    ),
    def(
        m::FIREFIGHT_PLACE,
        "Place a Firefight mark on the open map: a wave drop (ff_drop), a defend point (ff_base, `team` 0 or 1; default the team the placed ones leave short) or cover (ff_cover), at `position` (default the camera focus) facing `facing` radians: one netgame flag with its label, as scenario.add {block: label} does",
        r#"{"label":"ff_drop|ff_base|ff_cover","position?":"[x,y,z]","facing?":"number","team?":"integer"}"#,
        r#"{"flag":"integer"}"#,
        r#"{"label":"ff_drop","position":[1,2,0]}"#,
    ),
    def(
        m::FIREFIGHT_SET,
        "Set the Firefight tool's home team (0 red, 1 blue: whose base is home), the lives (`pool_start`, `per_round_bonus`), endless play (`endless`; false drops the scale and the set's skulls), how much each set grows (`scale`, 0 to 500 thousandths, endless only), the set's skulls (sets 2 to 4 of an endless definition; refused otherwise), the wave table's round, or the overlay in the World. `playtest`, after the edits, is the editor's Test my waves: the open map boots as a Forge session holding the setup as it is now, unsaved edits included, as Forge's open variant; the game's forge.waves.test then runs the set. Refused while Forge is on, while Forge's open variant has unsaved edits, with no wave drop, or with a defend point for one team alone; answered as `playtest`, the sentence of what was booted",
        r#"{"home?":"integer","pool_start?":"integer","per_round_bonus?":"integer","endless?":"boolean","scale?":"integer","set_skulls?":"[string]","round?":"integer","overlay?":"boolean","playtest?":"boolean"}"#,
        r#"{"home":"integer","round":"integer"}"#,
        r#"{"home":1,"pool_start":12,"round":1}"#,
    ),
    def(
        m::FIREFIGHT_WAVES,
        "Replace the whole wave set with `def` (a firefight definition, as the built-in sets are written), or `reset` it to Holdout. Refused, changing nothing, when the validator refuses it",
        r#"{"def?":"object","reset?":"boolean"}"#,
        r#"{"waves":"object"}"#,
        r#"{"reset":true}"#,
    ),
    def(
        m::FIREFIGHT_ROUND,
        "Edit a round of the wave set: `add` one like the last at the end, `remove` round `round`, set round `round`'s `skulls`, or set the gap before wave `wave` of round `round` (`gap_ticks`, 30 a second, at most 9,000). A round has five waves, the fifth its boss: waves are not added or removed",
        r#"{"round?":"integer","add?":"boolean","remove?":"boolean","skulls?":"[string]","wave?":"integer","gap_ticks?":"integer"}"#,
        r#"{"rounds":"integer"}"#,
        r#"{"round":0,"skulls":["catch","angry"]}"#,
    ),
    def(
        m::FIREFIGHT_SQUAD,
        "Edit a squad of wave `wave` of round `round` (zero-based): merge `set` (class, count {per_player, min, max}, drop edge|{prefer_zone: n}|{role: line|flank|heavy}, weapon_tier 0..3, arrival auto|foot|ship|pod|phantom|pelican: ship is the faction's ship, phantom and pelican name one whatever the faction) onto squad `squad`, add one like the wave's last when `squad` is left out, or `remove` it. Refused, changing nothing, when the validator refuses the set",
        r#"{"round":"integer","wave":"integer","squad?":"integer","set?":"object","remove?":"boolean"}"#,
        r#"{"squad":"object|null"}"#,
        r#"{"round":0,"wave":0,"squad":0,"set":{"class":"grunt","arrival":"pod"}}"#,
    ),
    def(
        m::FIREFIGHT_SUPPLY,
        "A weapon or ammo crate: with no `index`, place one (`kind` weapon or ammo, `item` the item collection's tag path, `position`, `facing`); with `index`, move it to `position` or `remove` it",
        r#"{"index?":"integer","kind?":"weapon|ammo","item?":"string","position?":"[x,y,z]","facing?":"number","remove?":"boolean"}"#,
        r#"{"supplies":"[object]"}"#,
        r#"{"kind":"weapon","item":"multiplayer\\powerups\\rocket_launcher","position":[3,0,1]}"#,
    ),
    def(
        m::FIREFIGHT_SAVE,
        "Save the Firefight setup as the open map's map variant in `package` or the edit target (map-variants/<map>/firefight.h2mapvariant): its marks, crates, ground recipe and wave set. Refused with no wave drop placed",
        r#"{"package?":"string"}"#,
        r#"{"package":"string","path":"string"}"#,
        r#"{"package":"firefight-example"}"#,
    ),
    def(
        m::SIEGE_STATUS,
        "The Siege tool on the open map: its sites by phase, the goal (final stand), each phase's attack and defend spawn areas, the gates and the phase they open in, each with its position, the phase timeline (the final assault last), why it cannot be saved yet, whether it differs from its saved variant, the editor's readiness list (`checklist`: sites, final stand, attack and defend spawns by phase, gates, saved), why the open level cannot take Siege (`blocked`, null on a multiplayer map), and the last Walk phases (`walk`: won, outcome, stale once the layout changed, a row a phase with the flag walked, each side's spawns opened and starts, gates opened, bots sent, and the script's lines; `{refused}` when the layout could not be walked). `walk` runs Walk phases first: the siege script on the fake game over the layout as it is now, one attacker on each phase's first site and then the goal. It checks the script's reading of the labels, not the map's geometry",
        r#"{"walk?":"boolean"}"#,
        r#"{"phases":"integer","sites":"[object]","goal":"object|null","attack":"[object]","defend":"[object]","gates":"[object]","timeline":"[object]","refusal":"string|null","checklist":"[{label,done,note,blocks}]","blocked":"string|null","walk":"object|null"}"#,
        "null",
    ),
    def(
        m::SIEGE_PLAN,
        "Plan from map: the Siege layout recipe over the open map as edited (as siege.layout plans it) becomes the tool's layout, to edit on the timeline",
        r#"{"attack?":"red|blue","per_side?":"integer","barriers?":"[string]"}"#,
        r#"{"phases":"integer","timeline":"[object]"}"#,
        r#"{"attack":"red","per_side":1}"#,
    ),
    def(
        m::SIEGE_SET,
        "Edit the Siege layout: the timeline's `phase`; `site` {flag, phase} (phase null takes it out); `goal` a flag index (null: none); `start` {start, side attack|defend, phase} (null phase: neither side); `gate` {block scenery|crates|machines|vehicles, index, phase} (null phase: no gate); the World `overlay`",
        r#"{"phase?":"integer","site?":"{flag,phase}","goal?":"flag index, or null","start?":"{start,side,phase}","gate?":"{block,index,phase}","overlay?":"boolean"}"#,
        r#"{"phases":"integer","timeline":"[object]"}"#,
        r#"{"site":{"flag":2,"phase":0},"goal":1}"#,
    ),
    def(
        m::SIEGE_SAVE,
        "Save the Siege layout as the open map's map variant in `package` or the edit target (map-variants/<map>/siege.h2mapvariant): labels on the map's own entries, as the built-in layouts are. Refused with no site, no goal or a phase with no site",
        r#"{"package?":"string"}"#,
        r#"{"package":"string","path":"string"}"#,
        r#"{"package":"siege-example"}"#,
    ),
    def(
        m::GAME_CONTENT_LIST,
        "With objects true, list object tags and scenario placements in the current level. Otherwise Game content: every game type, one row per .rules file: the built-in scripts, the examples and the packages' rules items. Each row has a stable `id`, its `origin` (built-in, example or package), title, source, the names of its `presets`, its handler count, its checks (`ok` false when it does not build), `used_by` (the open playlist file's entries that name one of its presets), the game type key it opens as (a starter label or a script item's asset id), its map mode and the `actions` game_content.open takes. `search` keeps rows with every word in the title, source or preset names; `origin` keeps one origin. Answers whether the page is shown and the map mode it was opened for",
        r#"{"search?":"string","origin?":"built-in|example|package","objects?":"boolean"}"#,
        r#"{"objects?":"[{tag,path,name,group,placements}]","shown?":"boolean","focus?":"string|null","rows?":"[{id,origin,title,source,presets,about,handlers,ok,checks,used_by,game_type,map_mode,actions}]"}"#,
        r#"{"search":"fire"}"#,
    ),
    def(
        m::GAME_CONTENT_OPEN,
        "With no `id`, show Game content. `objects` picks Objects or Game types. `object` picks a unique object by tag path, name or decimal tag ID. `angle` sets model yaw in degrees or `placement` frames a zero-based placement. With `id` (a row of game_content.list), run `action` on it (default open): open shows its game type page on `lens` (rules, presets or map-setup; default rules), map-setup opens it on Map setup, playtest starts it (a map mode's own test, else Launch on the open level), reveal shows a package's file in the Finder. UNSAVED when it would replace a script with unsaved edits, unless `discard` is true. Answers what happened and the game type page's key and lens",
        r#"{"objects?":"boolean","object?":"string","angle?":"number","placement?":"integer","id?":"string","action?":"open|playtest|map-setup|reveal","lens?":"rules|presets|map-setup","discard?":"boolean"}"#,
        r#"{"said":"string","front":"string|null","game_type":"string|null","lens":"string"}"#,
        r#"{"id":"firefight","action":"open","lens":"presets"}"#,
    ),
    def(
        m::GAME_TYPE_STATUS,
        "The game type page: the game type of the script open in the rules editor (`key` a starter label or a script item's asset id), its retail type and map mode, the lens in front, each lens's unsaved state, why its Save would be refused and whether the page offers it (`offered`: every lens on every view; `map_mode` says whether Map setup has an editor, Firefight and Siege, or says there is none), its presets (name and how many values each sets), and a replacement waiting on Save, Discard or Cancel",
        "{}",
        r#"{"key":"string|null","title":"string","retail_type":"string|null","map_mode":"string|null","lens":"string","lenses":"[{lens,offered,dirty,save_refused}]","presets":"[{name,values}]","pending_replace":"string|null"}"#,
        "null",
    ),
    def(
        m::GAME_TYPE_LENS,
        "Show a lens of the game type page: rules (the script editor), presets (the file's preset blocks and the selected one's form) or map-setup (the open map's Firefight or Siege layout). Answers what game_type.status does",
        r#"{"lens":"rules|presets|map-setup"}"#,
        r#"{"key":"string|null","lens":"string"}"#,
        r#"{"lens":"presets"}"#,
    ),
    def(
        m::GAME_TYPE_SAVE,
        "Save the game type page: rules and presets are one file, saved together to `package` or the edit target as a rules item; map-setup saves the open map's map variant to `package` or the edit target. REFUSED with the lens's reason (game_type.status's save_refused). Answers {lens, package, path}",
        r#"{"lens":"rules|presets|map-setup","package?":"string"}"#,
        r#"{"lens":"string","path":"string","package":"string"}"#,
        r#"{"lens":"rules","package":"rules-example"}"#,
    ),
    def(
        m::GAME_TYPE_PRESET_LIST,
        "The open game type's presets, the `preset` blocks of its .rules file in source order: each one's name, how many values it sets and its about; the one the Presets lens shows (`selected`), why the file gives none (`problem`, its first error when it does not build), whether the file has unsaved edits, and the lens's undo and redo",
        "{}",
        r#"{"game_type":"string","presets":"[{name,values,about}]","selected":"string|null","problem":"string|null","dirty":"boolean","can_undo":"boolean","can_redo":"boolean"}"#,
        "{}",
    ),
    def(
        m::GAME_TYPE_PRESET_OPEN,
        "Show preset `name` in the Presets lens, the page brought to that lens. Answers its form: name, about, values, the record's settings by page (each with its `id`, title, value, text, whether the preset `set`s it, the game type's own value as `default` and the `choices` the game offers), the script's options (index, name, label, value, text, default, set), the `issues` the game would reject, and `refused` when its values make no game variant",
        r#"{"name":"string"}"#,
        r#"{"name":"string","about":"string|null","values":"integer","refused":"string|null","issues":"[string]","pages":"[{title,settings:[{id,title,value,text,set,default,typed,choices}]}]","options":"[{index,name,label,value,text,default,set}]"}"#,
        r#"{"name":"Pro"}"#,
    ),
    def(
        m::GAME_TYPE_PRESET_SET,
        "Edit the shown preset (`name` shows it first): `settings` {setting: value} where a setting is its id, the name a script writes (score_limit) or its title (any case) and a value a number, true or false, or the label of one of its choices, or null for the game type's own value (the line comes out of the preset); `options` {option: value} by the script option's name; `about` its line (empty takes it out). Each change is written into the script's text as one step of the lens's history. Every change or none. Answers game_type.preset.open",
        r#"{"name?":"string","settings?":"object of setting id, script name or title to value","options?":"object of option name to value","about?":"string"}"#,
        r#"{"name":"string","values":"integer","pages":"array","options":"array"}"#,
        r#"{"name":"Pro","settings":{"score_limit":30}}"#,
    ),
    def(
        m::GAME_TYPE_PRESET_NEW,
        "A new preset in the open game type's file, under a free name (`name`, else \"New preset\"), with nothing set; with `duplicate` true a copy of the shown preset instead. REFUSED past 32 presets or when the script does not build. Answers game_type.preset.list",
        r#"{"name?":"string","duplicate?":"boolean"}"#,
        r#"{"game_type":"string","presets":"array","selected":"string|null"}"#,
        "{}",
    ),
    def(
        m::GAME_TYPE_PRESET_RENAME,
        "Rename preset `name` to `to`. REFUSED for a name another preset has or the language refuses. Answers game_type.preset.list",
        r#"{"name":"string","to":"string"}"#,
        r#"{"game_type":"string","presets":"array","selected":"string|null"}"#,
        r#"{"name":"Pro","to":"Pro Slayer"}"#,
    ),
    def(
        m::GAME_TYPE_PRESET_DELETE,
        "Take preset `name` out of the open game type's file; the lens shows the next one. Undo brings it back. Answers game_type.preset.list",
        r#"{"name":"string"}"#,
        r#"{"game_type":"string","presets":"array","selected":"string|null"}"#,
        r#"{"name":"Pro"}"#,
    ),
    def(
        m::GAME_TYPE_PRESET_EXPORT,
        "Write preset `name` (default: the shown one) as a .h2variant file at `path`, for a playlist or Live: the record its values make, the script's source with it. Answers {path}",
        r#"{"name?":"string","path":"string"}"#,
        r#"{"path":"string"}"#,
        r#"{"path":"/tmp/pro.h2variant"}"#,
    ),
    def(
        m::GAME_TYPE_PRESET_IMPORT,
        "Make a preset of the open game type from the .h2variant file at `path`: its values that differ from the defaults become the preset's lines, under its name (a free one when taken). REFUSED for a variant of another game type. Answers what was imported and game_type.preset.list",
        r#"{"path":"string"}"#,
        r#"{"said":"string","game_type":"string","presets":"array","selected":"string|null"}"#,
        r#"{"path":"/tmp/pro.h2variant"}"#,
    ),
    def(
        m::GAME_TYPE_PRESET_PLAYTEST,
        "Start preset `name` (default: the shown one) in Launch on the open level: it is written as a .h2variant file to Studio's cache and given to the game as game.play {mode: launch, variant} gives one. REFUSED with no level open. Answers what happened",
        r#"{"name?":"string"}"#,
        r#"{"said":"string"}"#,
        "{}",
    ),
];

impl Provider for GameSetup {
    fn methods(&self) -> Vec<MethodDef> {
        METHODS.to_vec()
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
            m::GAME_CONTENT_LIST => game_content_list(app, p),
            m::GAME_CONTENT_OPEN => game_content_open(app, p),
            m::GAME_TYPE_STATUS => Ok(app.game_type_json()),
            m::GAME_TYPE_LENS => lens_of(p).map(|lens| {
                app.game_type_lens(lens);
                app.game_type_json()
            }),
            m::GAME_TYPE_SAVE => game_type_save(app, p),
            m::GAME_TYPE_PRESET_LIST if !app.rules.opened => Err(refused("no game type is open: game_content.open opens one")),
            m::GAME_TYPE_PRESET_LIST => Ok(app.presets_json()),
            m::GAME_TYPE_PRESET_OPEN => preset_open(app, p),
            m::GAME_TYPE_PRESET_SET => preset_set(app, p),
            m::GAME_TYPE_PRESET_NEW => preset_new(app, p),
            m::GAME_TYPE_PRESET_RENAME => preset_rename(app, p),
            m::GAME_TYPE_PRESET_DELETE => preset_delete(app, p),
            m::GAME_TYPE_PRESET_EXPORT => preset_export(app, p),
            m::GAME_TYPE_PRESET_IMPORT => preset_import(app, p),
            m::GAME_TYPE_PRESET_PLAYTEST => preset_playtest(app, p),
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
fn save_as(p: &P) -> Result<Option<crate::app::game_setup::SaveAs>, agent_proto::RpcError> {
    use crate::app::game_setup::SaveAs;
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
        app.campaign_levels().into_iter().map(|l| json!({"game": l.game, "map": l.map, "name": l.name, "state": l.state.word(), "why": l.state.why()})).collect();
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
        // Its title, as the page's Add names it.
        let titled = |app: &App| {
            let mut levels = app.campaign_levels().into_iter();
            levels.find(|l| l.game == game && l.map.eq_ignore_ascii_case(&map)).map(|l| l.name)
        };
        let name = field("name").or_else(|| titled(app)).unwrap_or_else(|| map.clone());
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
    Ok(json!({"mission": mission, "opened": true, "started": played.started, "settings_sent": played.started, "on": played.on}))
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
    Lens::of(word).ok_or_else(|| invalid(format!("no lens {word:?}: rules, presets or map-setup")))
}

fn game_content_list(app: &mut App, p: &P) -> Reply {
    use crate::app::game_setup::game_content::Origin;
    let origin = match p.opt_str("origin")? {
        Some(word) => Some(Origin::of(word).ok_or_else(|| invalid(format!("no origin {word:?}: built-in, example or package")))?),
        None => None,
    };
    let search = p.opt_str("search")?.unwrap_or("").to_owned();
    if p.bool("objects")? {
        let find = search.to_lowercase();
        let objects: Vec<_> = crate::app::game_setup::objects::catalogue(app).into_iter().filter(|o| {
            let text = format!("{} {} {}", o.group, o.name, o.path).to_lowercase();
            find.split_whitespace().all(|word| text.contains(word))
        }).map(|o| {
            let placements: Vec<_> = o.places.iter().map(|p| json!({"name":p.name,"position":p.position,"facing":p.facing})).collect();
            json!({"tag":o.id.0.to_string(),"path":o.path,"name":o.name,"group":o.group,"placements":placements})
        }).collect();
        return Ok(json!({"objects":objects}));
    }
    Ok(app.game_content_json(&search, origin))
}

fn game_content_open(app: &mut App, p: &P) -> Reply {
    use crate::app::game_setup::SetupAction;
    use crate::app::game_setup::game_content::RowAction;
    let object = p.opt_str("object")?;
    let placement = p.opt_usize("placement")?;
    let angle = p.get("angle").map(|v| v.as_f64().filter(|n| n.is_finite()).map(|n| (n % 360.0) as f32)
        .ok_or_else(|| invalid("angle must be a number in degrees"))).transpose()?;
    if (angle.is_some() || placement.is_some()) && object.is_none() {
        return Err(invalid("Choose an object first"));
    }
    if p.has("id") && (object.is_some() || p.has("objects")) || angle.is_some() && placement.is_some() {
        return Err(invalid("Choose one game type, model view or placement"));
    }
    let Some(id) = p.opt_str("id")? else {
        if let Some(name) = object {
            let rows = crate::app::game_setup::objects::catalogue(app);
            let mut found = rows.iter().filter(|o| o.path.eq_ignore_ascii_case(name) || o.name.eq_ignore_ascii_case(name) || o.id.0.to_string() == name);
            let Some(row) = found.next() else { return Err(invalid("No such object in this level")); };
            if found.next().is_some() { return Err(invalid("Use the tag ID from game_content.list to pick one object")); }
            if placement.is_some_and(|n| n >= row.places.len()) { return Err(invalid("No such placement for this object")); }
            let pick = &mut app.game_setup.objects;
            pick.show = Some(true);
            pick.id = Some(row.id);
            pick.angle = angle;
            pick.place = placement;
            pick.query.clear();
        } else if p.has("objects") {
            app.game_setup.objects.show = Some(p.bool("objects")?);
        }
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
        Some(word) => RowAction::of(word).ok_or_else(|| invalid(format!("no action {word:?}: open, playtest, map-setup or reveal")))?,
        None => RowAction::Open,
    };
    let lens = if p.has("lens") { Some(lens_of(p)?) } else { None };
    let discard = p.bool("discard")?;
    if !discard && let Some(what) = app.game_content_replaces(&row, act) {
        return Err(err(code::UNSAVED, format!("{what}: save it, or pass discard: true")));
    }
    let said = app.game_content_open(&id, act, lens, discard).map_err(refused)?;
    Ok(json!({
        "said": said,
        "front": app.front_doc().map(|d| app.doc_id(d)),
        "game_type": app.game_type_key(),
        "lens": app.game_setup.game_type.lens.word(),
    }))
}

fn game_type_save(app: &mut App, p: &P) -> Reply {
    use crate::app::game_setup::MapMode;
    use crate::app::game_setup::game_type::Lens;
    let lens = lens_of(p)?;
    if let Some(why) = app.game_type_save_refusal(lens) {
        return Err(refused(why));
    }
    let mut out = match lens {
        Lens::Rules | Lens::Presets => {
            save(app, p, |app, target| app.save_rules_item(target).map(|path| path.display().to_string()))?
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

// ---- a game type's presets ----

/// Runs one edit of the Presets lens, as its controls do. Each is a step of
/// its own.
fn preset(app: &mut App, e: crate::app::game_setup::presets::PresetEdit) -> Result<String, agent_proto::RpcError> {
    let said = app.preset_apply(e).map_err(refused);
    app.game_setup.presets.seal();
    said
}

/// Shows preset `name` (when given) on the Presets lens.
fn preset_show(app: &mut App, name: Option<&str>) -> Result<(), agent_proto::RpcError> {
    use crate::app::game_setup::game_type::Lens;
    use crate::app::game_setup::presets::PresetEdit;
    if !app.rules.opened {
        return Err(refused("no game type is open: game_content.open opens one"));
    }
    app.game_type_lens(Lens::Presets);
    if let Some(name) = name
        && app.game_setup.presets.selected.as_deref() != Some(name)
    {
        preset(app, PresetEdit::Select(name.to_owned()))?;
    }
    Ok(())
}

fn preset_open(app: &mut App, p: &P) -> Reply {
    preset_show(app, Some(p.str("name")?))?;
    Ok(app.preset_form_json())
}

/// The setting a `settings` key names: its id, the name a script writes
/// (`score_limit`), or its title in any case.
fn setting_of(app: &mut App, key: &str) -> Result<variants::record::SettingId, agent_proto::RpcError> {
    use variants::record::SettingId;
    let e = app.presets_editor();
    let v = e.current().ok_or_else(|| refused("no preset is shown: game_type.preset.open shows one"))?;
    let ids = e.schema().pages_for(v.game_type()).into_iter().flat_map(|page| page.settings.clone()).collect::<Vec<_>>();
    if let Ok(n) = key.parse::<u32>()
        && ids.contains(&SettingId(n))
    {
        return Ok(SettingId(n));
    }
    // The name the script writes (`score_limit`), then the form's title.
    if let Some(n) = rules::settings::named(key).and_then(|(_, row)| row.setting(v.game_type().engine() as u8))
        && ids.contains(&SettingId(n))
    {
        return Ok(SettingId(n));
    }
    let want = key.replace('_', " ").to_lowercase();
    ids.into_iter()
        .find(|id| e.schema().settings.get(id).is_some_and(|d| d.title.to_lowercase() == want || d.title.to_lowercase().replace(' ', "_") == key.to_lowercase()))
        .ok_or_else(|| invalid(format!("{} has no setting {key:?}: game_type.preset.open lists them", v.game_type().label())))
}

/// A value for setting `id`: a number, true or false, or a choice's label.
fn setting_value(app: &mut App, id: variants::record::SettingId, v: &Value) -> Result<i32, agent_proto::RpcError> {
    // null: the game type's own value, which takes the line out of the preset.
    if v.is_null() {
        return app.preset_defaults().and_then(|d| d.get(id)).ok_or_else(|| refused("the game type has no value of its own for that setting"));
    }
    if let Some(b) = v.as_bool() {
        return Ok(i32::from(b));
    }
    if let Some(n) = v.as_i64() {
        return i32::try_from(n).map_err(|_| invalid(format!("{n} is out of range")));
    }
    let text = v.as_str().ok_or_else(|| invalid("a setting's value is a number, true or false, or a choice's label"))?;
    let e = app.presets_editor();
    let def = e.schema().settings.get(&id).ok_or_else(|| invalid("no such setting"))?;
    def.choices
        .iter()
        .find(|c| c.label.eq_ignore_ascii_case(text))
        .map(|c| c.value)
        .ok_or_else(|| invalid(format!("{} has no choice {text:?}", def.title)))
}

/// A script option `name` names, and the value `v` gives it.
fn option_of(app: &mut App, name: &str, v: &Value) -> Result<(usize, i32), agent_proto::RpcError> {
    use variants::panel::OptionKind;
    let ir = app.presets_parsed().ir.clone().ok_or_else(|| refused("the script does not build"))?;
    let e = app.presets_editor();
    let rec = e.current().ok_or_else(|| refused("no preset is shown: game_type.preset.open shows one"))?;
    let view = variants::panel::script_view(&ir, rec);
    let o = view
        .options
        .iter()
        .find(|o| o.name.eq_ignore_ascii_case(name) || o.label.eq_ignore_ascii_case(name))
        .ok_or_else(|| invalid(format!("the script has no option {name:?}")))?;
    let value = match (&o.kind, v) {
        (_, Value::Bool(b)) => i32::from(*b),
        (OptionKind::Enum { lo, values }, Value::String(s)) => {
            let i = values.iter().position(|x| x.eq_ignore_ascii_case(s)).ok_or_else(|| invalid(format!("{name} has no value {s:?}")))?;
            lo + i as i32
        }
        (_, v) => v.as_i64().and_then(|n| i32::try_from(n).ok()).ok_or_else(|| invalid(format!("{name} takes a number")))?,
    };
    Ok((o.index, value))
}

fn preset_set(app: &mut App, p: &P) -> Reply {
    use crate::app::game_setup::presets::PresetEdit;
    preset_show(app, p.opt_str("name")?)?;
    let mut edits = Vec::new();
    if let Some(settings) = p.get("settings") {
        let settings = settings.as_object().ok_or_else(|| invalid("settings is an object of setting to value"))?;
        for (key, v) in settings {
            let id = setting_of(app, key)?;
            edits.push(PresetEdit::Set { id, value: setting_value(app, id, v)? });
        }
    }
    if let Some(options) = p.get("options") {
        let options = options.as_object().ok_or_else(|| invalid("options is an object of option name to value"))?;
        for (name, v) in options {
            let (index, value) = option_of(app, name, v)?;
            edits.push(PresetEdit::Option { index, value });
        }
    }
    if let Some(about) = p.opt_str("about")? {
        edits.push(PresetEdit::About(about.to_owned()));
    }
    // Every change or none: a refused one puts back the text.
    let before = app.rules.text.clone();
    for e in edits {
        if let Err(why) = preset(app, e) {
            app.rules.set_text(before);
            app.presets_sync();
            return Err(why);
        }
    }
    Ok(app.preset_form_json())
}

fn preset_new(app: &mut App, p: &P) -> Reply {
    use crate::app::game_setup::presets::PresetEdit;
    preset_show(app, None)?;
    preset(app, if p.bool("duplicate")? { PresetEdit::Duplicate } else { PresetEdit::New })?;
    if let Some(name) = p.opt_str("name")?
        && app.game_setup.presets.selected.as_deref() != Some(name)
    {
        preset(app, PresetEdit::Rename(name.to_owned()))?;
    }
    Ok(app.presets_json())
}

fn preset_rename(app: &mut App, p: &P) -> Reply {
    use crate::app::game_setup::presets::PresetEdit;
    preset_show(app, Some(p.str("name")?))?;
    preset(app, PresetEdit::Rename(p.str("to")?.to_owned()))?;
    Ok(app.presets_json())
}

fn preset_delete(app: &mut App, p: &P) -> Reply {
    use crate::app::game_setup::presets::PresetEdit;
    preset_show(app, Some(p.str("name")?))?;
    preset(app, PresetEdit::Delete)?;
    Ok(app.presets_json())
}

fn preset_export(app: &mut App, p: &P) -> Reply {
    use crate::app::game_setup::presets::PresetEdit;
    preset_show(app, p.opt_str("name")?)?;
    let path = std::path::PathBuf::from(p.str("path")?);
    preset(app, PresetEdit::Export(path.clone()))?;
    Ok(json!({"path": path.display().to_string()}))
}

fn preset_import(app: &mut App, p: &P) -> Reply {
    use crate::app::game_setup::presets::PresetEdit;
    preset_show(app, None)?;
    let said = preset(app, PresetEdit::Import(p.str("path")?.into()))?;
    let mut out = app.presets_json();
    out["said"] = json!(said);
    Ok(out)
}

fn preset_playtest(app: &mut App, p: &P) -> Reply {
    use crate::app::game_setup::presets::PresetEdit;
    preset_show(app, p.opt_str("name")?)?;
    Ok(json!({"said": preset(app, PresetEdit::Playtest)?}))
}
