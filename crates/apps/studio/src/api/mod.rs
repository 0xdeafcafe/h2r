//! The studio agent API (docs/apps/studio/agent-api/agent-api.md): every edit the window
//! makes, as a JSON method over a local socket, in the style of the game's
//! `h2 agent`.
//!
//! - [`METHODS`]: every method with its params, result and an example;
//!   `session.methods` serves it, so the API describes itself.
//! - [`Api::call`]: checks the params against the method's shape, then
//!   runs it. Edits become [`Action`]s through [`App::perform`], the same
//!   path the window's clicks take ([`App::dispatch`]), so the window and
//!   the API make identical documents.
//! - [`server`]: the Unix socket. Connection threads only queue; whoever
//!   owns the [`App`] answers ([`Api::pump`]): the window between frames
//!   (the user sees an agent's edits live), or `h2studio --serve`.
//! - [`seams`]: where the parallel tools plug in. A [`Provider`] answers
//!   methods ahead of the built-in ones: the Tags tool's `tag.*` and the
//!   HUD tool's `hud.*`, and `model.*`; `model.colors`, `model.emblem` and
//!   `custom.*` are planned, answering NOT_YET until one does.
//!
//! [`Action`]: crate::app::Action
//! [`App::dispatch`]: crate::App::dispatch

use agent_proto::{Request, Response, RpcError, memory_forensics as mem};
use serde_json::{Value, json};
use studio_proto::{code, method as m};

use crate::App;

mod ai;
mod aim;
pub(crate) mod anim;
mod areas;
pub(crate) mod bsp_mesh;
mod bsp_build;
mod bsp_whole;
mod interact;
mod layout;
mod leaving;
mod assets;
mod asset_compile;
mod bitmaps;
mod card;
mod change_page;
mod change_rows;
pub(crate) mod blockout;
mod blockout_doc;
mod structure;
mod upscale;
mod building;
mod blockout_edit;
mod plan;
mod concepts;
mod look;
#[cfg(all(feature = "native", debug_assertions))]
mod look_values;
mod globals;
mod level_values;
mod own_tags;
mod light_bake;
pub(crate) mod checks;
mod problems;
pub(crate) mod reference;
mod projects;
mod review;
mod stage;
mod stage_act;
pub(crate) mod stage_checks;
mod collision;
mod controls;
mod colour_sets;
mod colours;
pub(crate) mod command;
mod campaign_evolved_scan;
mod campaign_evolved_import;
mod sandbox_preview;
mod sandbox_design;
pub(crate) mod command_methods;
mod shader;
mod shader_graph;
mod h1_look;
mod h1_shaders;
mod curves;
pub(crate) mod effect;
mod fx;
mod fonts;
mod films;
pub(crate) mod doing;
mod later;
mod docs;
mod content;
mod extract;
mod imports;
mod disc;
mod forge_variants;
mod live_account;
mod game_setup;
mod game_script;
mod game_type_script;
mod game_type_steps;
mod geometry;
mod history;
mod hud;
pub(crate) mod hud_kit;
mod menus;
mod image_gen;
mod asset_maker;
pub(crate) mod assistant;
mod spark;
mod codex;
mod new_asset;
mod asset_flow;

/// The game a tag path is from (`halo1`, `halo2`, `halo3`).
pub(crate) fn tag_search_game_of(path: &str) -> &'static str {
    tag_search::game_of(path)
}

/// The game `query` names (`halo1`, `halo2`, `halo3`), as `tag.search`
/// reads it.
pub(crate) fn tag_search_game(query: &str) -> Option<&'static str> {
    tag_search::parse(query).game
}
mod import;
mod slot_art;
pub(crate) mod markers;
mod tool_options;
mod markers_check;
pub(crate) mod bench;
mod tags_side;
pub(crate) mod bench_compare;
mod bench_draft;
mod world;
mod light_tools;
mod lighting;
mod pose;
mod physics_lab;
mod profiler;
mod environment;
mod sky;
mod path;
mod other_games;
mod level_picture;
mod palettes;
mod place;
mod level_mood;
mod level_sky;
mod fog;
mod level_water;
mod skybox;
mod skybox_list;
mod skybox_place;
mod skybox_view;
mod terrain;
pub(crate) mod tools;
pub(crate) use tools::bring;
mod water;
mod inspect;
mod world_pick;
pub(crate) use blockout_doc::{default_gauges as blockout_default_gauges, load as blockout_load};
mod mirror;
mod model_damage;
mod model_bumps;
mod model_build;
#[cfg(test)]
mod model_build_tests;
mod model_file;
#[cfg(test)]
mod model_file_tests;
mod model_looks;
mod model_start;
mod model_bench;
mod model_wrap;
mod try_it;
pub(crate) mod models;
mod names;
mod nav;
mod new_map;
mod devices;
mod xbox;
mod scenery;
mod game;
mod game_wait;
mod ground;
mod games;
mod guide;
mod jobs;
mod play_changes;
mod ready_work;
mod siege;
mod nav_mesh;
pub(crate) mod game_link;
mod vr_bench;
pub(crate) mod vr_desk;
mod vr_look;
mod vr_editor;
mod params;
mod perf;
mod rebuild;
mod compare_renderers;
mod update;
pub(crate) mod packages;
pub(crate) mod preview;
mod tune;
mod director;
mod playlists;
mod play_check;
mod playtest;
mod training;
pub(crate) mod scenario;
pub(crate) mod camera_track;
pub(crate) mod cinematic_authored;
pub(crate) mod cinematic_marks;
pub(crate) mod cinematic_curves;
pub(crate) mod cinematics;
pub(crate) mod creatures;
pub(crate) mod encounters;
pub(crate) mod events;
mod mix;
pub(crate) mod recordings;
pub(crate) mod scripts;
pub mod scope;
pub mod seams;
mod shell;
mod shell_capture;
mod shell_press;
pub(crate) mod tour_state;
pub mod server;
pub(crate) mod sound;
pub(crate) mod lsnd;
#[cfg(feature = "native")]
mod faces;
mod lips;
#[cfg(feature = "native")]
mod film;
mod lipsync;
#[cfg(feature = "native")]
mod mocap;
mod string_ids;
pub(crate) mod strings;
pub(crate) mod sweep;
pub(crate) mod sound_edit;
mod pixels;
pub(crate) mod sound_measure;
mod tag_fields;
mod tag_draft;
mod tag_io;
mod tag_names;
mod tag_outline;
mod tag_picture;
mod tag_steer;
mod tag_units;
mod tag_search;
mod tags;
pub(crate) mod ui_check;
mod ui_kit;
mod ui_browse;
mod ui_export;
mod ui_edit;
mod ui_retail;
mod ui_flow;
mod ui_rules;
mod ui_setting;
mod ui_screens;
mod menu;
mod view;
pub(crate) use view::{Gpu as PageGpu, preview_picture, still};
mod voice;
mod voice_clone;
#[cfg(test)]
pub(crate) use voice_clone::test_setup as test_voices;
mod voice_newline;
mod voice_screen;
mod voice_teach;
mod voice_inventory;
mod nodes;
mod chain;
mod patches;
mod changes;
mod workspace;

#[cfg(test)]
pub(crate) mod tests;

pub(crate) use history::history_command;

pub use params::P;
pub(crate) use params::block_name;
pub use seams::Provider;

/// One method: what it does, its params and result, and an example call.
///
/// `params` and `result` are shapes: a JSON object whose keys are the
/// fields (a trailing `?` marks an optional one) and whose values name the
/// type (`"string"`, `"integer"`, `"number"`, `"boolean"`, `"[x,y,z]"`,
/// `"any"`, or a nested shape). [`Api::call`] refuses a param the shape
/// does not name, and a missing required one.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct MethodDef {
    pub name: &'static str,
    pub summary: &'static str,
    pub params: &'static str,
    pub result: &'static str,
    /// Example params (`null` for none).
    pub example: &'static str,
    /// Planned and not built: who builds it.
    pub planned: Option<&'static str>,
}

impl MethodDef {
    /// The same with its texts as `say` has them: this system's words for
    /// the machine, its keys and its password store
    /// (`host_shell::words::fixed`). No field's name is one of those words.
    pub(crate) fn said(self, say: impl Fn(&'static str) -> &'static str) -> MethodDef {
        MethodDef { summary: say(self.summary), params: say(self.params), result: say(self.result), ..self }
    }
}

const fn def(
    name: &'static str,
    summary: &'static str,
    params: &'static str,
    result: &'static str,
    example: &'static str,
) -> MethodDef {
    MethodDef {
        name,
        summary,
        params,
        result,
        example,
        planned: None,
    }
}

const fn planned(
    name: &'static str,
    summary: &'static str,
    params: &'static str,
    lane: &'static str,
) -> MethodDef {
    MethodDef {
        name,
        summary,
        params,
        result: "{}",
        example: "null",
        planned: Some(lane),
    }
}

/// Every method, in the order `session.methods` lists them.
pub const METHODS: &[MethodDef] = &[
    def(
        agent_proto::method::HOST_MEMORY,
        "Process footprint, limits, recent samples, probes and report files",
        r#"{"report?":"boolean"}"#,
        r#"{"footprint_bytes":"integer","peak_bytes":"integer","soft":"integer","hard":"integer","growth_bytes_per_min":"number","samples":"[[t_ms,bytes]]","probes":"object","reports":"[path]"}"#,
        "null",
    ),
    def(
        mem::HISTORY,
        "Read a page of the editor's memory flight recorder",
        r#"{"since_ms?":"integer"}"#,
        r#"{"records":"[record]","next_since_ms":"integer|null"}"#,
        "null",
    ),
    def(
        mem::HEAP,
        "Live allocation counts and bytes per tag, and top live sampled stacks",
        r#"{"top?":"integer (1..128, default 20)"}"#,
        r#"{"tags":"object","stacks":"[stack]","sample_interval_bytes":"integer","dropped_samples":"integer"}"#,
        r#"{"top":20}"#,
    ),
    def(
        mem::GPU,
        "Live graphics resource counts, tracked bytes and driver totals",
        "{}",
        r#"{"metric name":"integer"}"#,
        "null",
    ),
    def(
        mem::DIFF,
        "Rank memory growth between a recorded uptime and the latest record",
        r#"{"from_ms":"integer"}"#,
        r#"{"from_ms":"integer","to_ms":"integer","footprint_delta":"integer","growers":"[change]"}"#,
        r#"{"from_ms":0}"#,
    ),
    def(
        mem::POSTMORTEM,
        "Explain a dead process's recording in the memory report directory",
        r#"{"pid?":"integer"}"#,
        r#"{"pid":"integer","file":"path","diff":"object","reports":"[path]","report":"object|null"}"#,
        "null",
    ),
    def(
        m::STATUS,
        "The editor: protocol, window or headless, the tool shown, the source, every document, and the safe start on offer after a run that did not end (null when none; held: a session waits for Restore)",
        "{}",
        r#"{"protocol":"integer","window":"boolean","tool":"string","source":"string|null","docs":"[doc.list entry]","safe_start":"null|{held:boolean}"}"#,
        "null",
    ),
    def(
        m::SESSION_BIND,
        "Bind this agent-listener connection to an agent session's grant; the first request there, and refused on the ordinary socket (docs/apps/studio/studio-agent.md)",
        r#"{"token":"string"}"#,
        r#"{"session":"string","mode":"ask|edit|auto","project":"[package id]","window":"string"}"#,
        r#"{"token":"h2sa.<window>.<secret>"}"#,
    ),
    def(
        m::METHODS,
        "Every method with its params, result, an example and whether it is built. `prefix` keeps the methods whose name starts with it (`shell.`, `blockout`), `match` those whose name or summary holds every word of it (case-blind: `new map`), and `brief` answers each as {name, help, status} with `help` the summary's first sentence, to scan 700 methods in a screenful",
        r#"{"prefix?":"string","match?":"string","brief?":"boolean"}"#,
        r#"[{"name":"string","summary":"string","params":"shape","result":"shape","example":"any","status":"ready|planned","lane?":"string"}]"#,
        r#"{"prefix":"shell.","brief":true}"#,
    ),
    def(
        m::LOG,
        "The editor's log, newest last",
        r#"{"last?":"integer (default 20)"}"#,
        r#"[{"at":"number","error":"boolean","text":"string"}]"#,
        r#"{"last":5}"#,
    ),
    def(
        m::SESSION_SAFE_START,
        "Answer the safe start ick offers after a run that did not end, as Home's buttons do: safe keeps the default layout and starts no game (the held session is dropped and the next clean close writes over it), restore applies the session the crashed run left. REFUSED when no safe start is on offer (session.status safe_start is null)",
        r#"{"choice":"safe|restore"}"#,
        r#"{"choice":"safe|restore","restored":"boolean (a held session was applied)","tool":"string","home":"boolean"}"#,
        r#"{"choice":"safe"}"#,
    ),
    def(
        m::GET_STARTED_READ,
        "Home as the window shows it: whether it is showing (home), what needs attention (message and repair action per row), where the install stands (looking, empty, installing, missing_content or ready, with the counts), the safe start on offer, and the held session Continue would reopen with its check: ok, the blockers that keep Continue off, the parts left out, and level_check: found (the level is in the saved source's list of maps, the Map Pack or the tag store), unchecked (only its source was found; the level is checked when it opens) or none (no level). continue is null when no session is held. work is Where you were: every document that was in front, the newest first, with what was changed in it",
        "{}",
        r#"{"home":"boolean","attention":[{"message":"string","action":"string"}],"content":{"state":"looking|empty|installing|missing_content|ready","scanned":"boolean","levels":"integer","to_import":"integer","installing":"null|{source,line}","source_open":"boolean"},"safe_start":"null|{held:boolean}","continue":"null|{title,line,source,level,package,repository,tool,tabs,interrupted,ok,blockers:[string],left_out:[string],level_check:none|found|unchecked}","continue_failed":"string|null","work":[{"id":"string","title":"string","kind":"level|scripts|cinematics|tag|package|thing|game_type|hud|menu|playlists|voice|variant|film|screenshot","map":"string","package":"string","at":"integer (seconds since 1970)","near":"string","unsaved":"boolean","changes":["string"]}]}"#,
        "{}",
    ),
    def(
        m::GET_STARTED_CONTINUE,
        "Home's Carry on: check the held session and reopen it (App::continue_session). The game is never started and its own window never reopened. REFUSED with the blockers when it does not check out, or when no session is held; the session stays held until its level lands",
        "{}",
        r#"{"continue":"the plan it applied, as get_started.read words it","home":"boolean","tool":"string"}"#,
        "{}",
    ),
    def(
        m::GET_STARTED_OPEN,
        "Open a row of Home's Where you were (get_started.read work) as a double click does: its level, then its page, with the camera and what was picked as they were left. A level that loads in the background lands after the answer (source.status). REFUSED for an id that is not on the list, or whose level no open disc has",
        r#"{"id":"string"}"#,
        r#"{"opening":"string (its title)"}"#,
        r#"{"id":"world||lockout"}"#,
    ),
    def(
        m::GET_STARTED_FORGET,
        "Take a row of Home's Where you were off the list. Its files stay as they are. REFUSED for an id that is not on the list",
        r#"{"id":"string"}"#,
        r#"{"forgotten":"string (its title)"}"#,
        r#"{"id":"world||lockout"}"#,
    ),
    def(
        m::GUIDE_READ,
        "The guide. Without page, every page there is, with its folder. With one, its words: what is done there, the ways to open the editor, and each section with its lines (*a name* in stars, `a key` in backticks). A page of something to make has its steps and what a try opens (tries), with why it cannot be tried now (off). shell.open {page:\"guide:sound\"} shows one",
        r#"{"page?":"string"}"#,
        r#"{"pages?":[{"id":"string","title":"string","folder":"string"}],"id?":"string","title?":"string","lead?":"string","opens?":["string"],"sections?":[{"title":"string","lines":["string"]}],"next?":["string"],"tries?":"null|{id,steps:[string],level,needs,off}"}"#,
        r#"{"page":"sound"}"#,
    ),
    def(
        m::GUIDE_TRY,
        "Try it, as the guide's button does: make the Practice package if there is none, have saves go to it, open the level the topic is tried in, then its editor. id is a topic's (guide.read tries.id: level, building, sky, model, colour, sound, voice, cinematic, hud or game-type) or its page's (make-sound). A level that loads in the background lands after the answer (source.status). REFUSED without the level's disc, while a level is opening, or with unsaved changes while saves go to another package",
        r#"{"id":"string"}"#,
        r#"{"trying":"string (its name)","saves_to":"string (a package id)"}"#,
        r#"{"id":"level"}"#,
    ),
    def(
        m::GUIDE_PRACTICE,
        "The Practice package, where what the guide's Try it changes is kept: how many things are in it (null while there is none), whether saves go to it, where they went before, and whether one that was thrown away can be put back. act does what the guide's buttons do: again puts an empty one in its place, throw takes it away, leave has saves go where they went before, back puts the last one taken away in its place. REFUSED with unsaved changes, or with nothing to act on",
        r#"{"act?":"again|throw|leave|back"}"#,
        r#"{"package":"string","things":"integer|null","saves":"boolean","before":"string|null","put_back":"boolean"}"#,
        r#"{"act":"again"}"#,
    ),
    def(
        m::SOURCE_OPEN,
        "Open a disc image, a .map file or a folder of maps as the source (a lone .map opens straight into the scenario tool)",
        r#"{"path":"string","discard?":"boolean"}"#,
        r#"{"maps":"[string]","loaded":"string|null","log":"[string]"}"#,
        r#"{"path":"$MAP"}"#,
    ),
    def(
        m::SOURCE_MAPS,
        "The source maps and library entries with their picker groups, the map loaded, and every level the Open level picker can offer by game, source, edition and state",
        "{}",
        r#"{"level_sources":"[{id,game,game_label,source,edition,path,state,availability,opens,levels}]","levels":"[{game,source,edition,mode,map,label,path,state,availability,opens}]","levels_scanning":"bool","source":"string|null","maps":"[string]","map_entries":"[{map,label,group}]","halo1_maps":"[{map,label,group}]","map_pack":"[{map,label,group}]","loaded":"string|null","packages":"[{key,map,label,group}]"}"#,
        "null",
    ),
    def(
        "campaign-evolved.open",
        "Open one Campaign Evolved container or a folder in the background. Alias for campaign-evolved.scan.open; poll scan.state for the package tree and asset facts.",
        r#"{"path":"string (.utoc, .pak or folder)","map?":"string (container stem when path is a folder)","definitions?":"string","discard?":"boolean"}"#,
        r#"{"id":"integer","cursor":"integer","done":"boolean","events":"[object]"}"#,
        r#"{"path":"$PAKS","map":"pakchunk510-windows"}"#,
    ),
    def(
        m::ASSET_LIST,
        "The browser's rows. root tags (the default): every tag of the tags tree by path, one row for a tag all its maps hold alike and `variants` (each with its maps) where they differ, plus the tags packages add (`new`, badge `new in <package>`); a tag an edit line touches has badge `edited by <package>`. With the store's catalogue (`tag_repo_build::catalogue`, `assets.idx`) a tag's contents are its assets by hash: files that differ only in what ties them to their map are one asset, `hash` is the tag's asset when it has one, each entry of `variants` is one asset (`hash`, `files`, `variant`, `maps`) and `used` names the keys whose tags reference it. Without a catalogue, or with a stale one (a line in `problems`), a content is a file and `variants` lists them (`variant`, `maps`). root packages: the set (a package per row), or with `package` that package's items. root live: the server's offer (none is held offline). `kind` is Maps, Objects, Models, Animations, Bitmaps, Shaders, Effects, Sounds, Screens, HUDs, Strings, Other, a tag group, or Voices (a `voice:<id>` row for each character and the announcer, with `state` no dataset, dataset, fine-tuned or announcer, `minutes`, `pending_asr` and `tuned`); `map` keeps what that map holds; every word of `query` must match the path, group, kind or a package id",
        r#"{"root?":"tags|packages|live","package?":"string","kind?":"string","map?":"string","query?":"string","limit?":"integer"}"#,
        r#"{"root":"string","rows":"[{asset,root,kind,name,group?,path?,origin?,new?,badge?,packages?,hash?,maps?,variants?,used?,...}]","total":"integer","limit":"integer","truncated":"boolean","maps":"[string]","kinds":"[string]","problems":"[string]"}"#,
        r#"{"kind":"Objects","query":"rifle"}"#,
    ),
    def(
        m::ASSETS_TREE,
        "The Content tree's folders and rows (`app::content_tree`): one row per tag path under the roots levels, tags, rules, ui and voices. `path` (default none, above the roots) is a folder such as `tags/objects/weapons`; `folders` are the folders below it down to `depth` levels (default 1, at most 16), each with its row `count`, and `rows` are the rows directly in it, each with `origin` (disc, project or package, with `package`) and `versions`. `filter` keeps the rows whose path, group or package has every word, and the folders above them, with counts of the matches",
        r#"{"path?":"string","filter?":"string","depth?":"integer"}"#,
        r#"{"path":"string","filter":"string","count":"integer","folders":"[{path,name,count,depth}]","rows":"[{asset,name,group,origin,package,versions}]","revision":"integer"}"#,
        r#"{"path":"tags","depth":2,"filter":"rifle"}"#,
    ),
    def(
        m::ASSET_THUMB,
        "A thumbnail as a PNG path, the picture a Browser row draws. A package's bitmap item (item:<package>:<n>) with a PNG source: the PNG as it is. A bitmap tag (tag:bitm:<path>) the open map holds: image 0 at its base level, shrunk to 64 pixels on its longer side (`width`, `height`; `source` is the map). A bitmap no open map holds and every other tag (a model, a waveform, a screen) answer not-yet",
        r#"{"asset":"string","out?":"string"}"#,
        r#"{"asset":"string","path":"string","bytes":"integer","source":"string|null","width?":"integer","height?":"integer"}"#,
        r#"{"asset":"item:kit-test:2"}"#,
    ),
    def(
        m::ASSET_COPY,
        "Copy into a package: a new `tag` item `like:` the tag of the tree, in a package under <data>/packages/ (the source file holds no bytes of the disc's tag; the lock is rewritten). The new path is `to`, or the tag's path with _copy added. Opens the authored source tab and answers its id in `doc`. The package defaults to the edit target",
        r#"{"asset":"string (tag:<group>:<path>)","package?":"string","to?":"string"}"#,
        r#"{"package":"string","from":"string","tag":"string","source":"string","item":"integer","dir":"string","doc":"string"}"#,
        r#"{"asset":"tag:weap:objects\\weapons\\rifle","package":"kit-test"}"#,
    ),
    def(
        m::ASSET_LINKS,
        "What an asset uses, what uses it and which editors open it, read each time (docs/apps/studio/studio-flow.md, \"Links\"). A tag: the tags it references (role = the target's kind: Model, Animations, Sounds, HUD, Projectile, Bitmaps, ...; `via` is `node <n> +<offset>` in its file), the voice that says it when it is a dialogue sound, and in used_by the tags that reference it and the packages that add or edit it. A `rules` or `variant` item: the other kind of its script key. Any other item: the tag it adds or edits, and its package. A package: its items and `requires`, and the packages that require it. A voice: in used_by the dialogue sounds its rules pick, in uses the target sounds of the lines it made. `editors` lists each editor with `why_not` when it cannot open. `problems` names what could not be read (a tag file that does not decode, a missing tree)",
        r#"{"asset":"string (tag:<group>:<path>, package:<id>, item:<package>:<n> or voice:<id>)"}"#,
        r#"{"asset":"string","uses":"[{asset,role,via}]","used_by":"[{asset,role,via}]","editors":"[{id,label,why_not}]","problems":"[string]"}"#,
        r#"{"asset":"package:kit-test"}"#,
    ),
    asset_compile::METHOD,
    def(
        m::ASSET_WHERE_USED,
        "Where used: the Browser lists what uses the asset, the `used_by` rows of asset.links, in place of its list (the window's Where used entry runs the same command), and the rows are answered. Double-click on a row, or shell.open, opens it. The view stays until the Browser's Clear or a root button",
        r#"{"asset":"string (tag:<group>:<path>, package:<id>, item:<package>:<n> or voice:<id>)"}"#,
        r#"{"asset":"string","view":"where_used","rows":"[{asset,role,via}]","total":"integer","problems":"[string]"}"#,
        r#"{"asset":"tag:weap:objects\\weapons\\rifle"}"#,
    ),
    def(
        m::ASSET_EDITS,
        "Show edits: the Browser lists the package items that change the asset, in place of its list (the window's Show edits entry runs the same command). A tag: each item with a patch on it in load order (`changed_by` of asset.links), `role` edit, patch or replaces, `via` where the item reaches and its lines, an overridden line marked. A package: its edits and tag-delta items and the items that replace an asset. An item and a voice are refused",
        r#"{"asset":"string (tag:<group>:<path> or package:<id>)"}"#,
        r#"{"asset":"string","view":"edits","rows":"[{asset,role,via}]","total":"integer","problems":"[string]"}"#,
        r#"{"asset":"tag:weap:objects\\weapons\\rifle"}"#,
    ),
    def(
        m::ASSET_DROP,
        "A source file into a package, as a file dropped on the window goes into the package the Browser shows: a .wav becomes a `sound` item that writes `sounds\\<name>`, a .png a `bitmap` item that writes `bitmaps\\<name>`, a model .yaml (or .yml) a `model` item that writes `models\\<name>\\model` with its sibling atlas PNG as a `data` item. `<name>` is the file's name made safe for a path; import.sound, import.bitmap and import.model take a tag of the caller's choosing and refuse the same files. A sound and a model open their source tab (`front`). The package defaults to the edit target. A file of another kind is refused: source.open opens a map",
        r#"{"file":"string (a .wav, .png, .yaml or .yml path)","package?":"string (a local package's id)"}"#,
        r#"{"file":"string","kind":"sound|bitmap|model","tag":"string","package":"string","front":"string|null","log":"[string]"}"#,
        r#"{"file":"$OUT/clip.wav","package":"mine"}"#,
    ),
    def(
        m::ASSET_FORK,
        "Fork for this map: the lines of a tag as they are for one map, in an `edits` item of a package under <data>/packages/ (`package`, else the edit target) whose `maps` names that map alone (`edits/<map>.yaml`). It is never a copy of the tag: every other level reads the asset as it was. Without `set` the lines are the ones the package's other `edits` items that reach the map have for the tag (the last to set a path wins); a package with none is refused, and so is a tag already forked for the map. With `set`, those lines are put in by path. The lock is rewritten",
        r#"{"tag":"string (<group>:<path> or tag:<group>:<path>)","map":"string","package?":"string","set?":"[{path,value,from?}]"}"#,
        r#"{"package":"string","tag":"string","map":"string","file":"string","item":"integer|null","lines":"integer","from_items":"[integer]","created":"boolean"}"#,
        r#"{"tag":"weap:objects\\weapons\\rifle","map":"example","package":"kit-test"}"#,
    ),
    def(
        m::ASSET_REVERT,
        "Take a tag's edit lines out of a package's `edits` items (`package`, else the edit target). With `map`, only the item that names that map alone (the fork `asset.fork` made); without, every `edits` item with an entry for the tag. An item left with no entry goes with its file, and the lock is rewritten. A tag with no line is refused",
        r#"{"tag":"string (<group>:<path> or tag:<group>:<path>)","map?":"string","package?":"string"}"#,
        r#"{"package":"string","tag":"string","map":"string|null","removed":"[{item,file,maps,lines,item_removed}]"}"#,
        r#"{"tag":"weap:objects\\weapons\\rifle","map":"example","package":"kit-test"}"#,
    ),
    def(
        m::PACKAGE_DIFF,
        "What a package (`id`, else the edit target) does, per asset, for a map of the open source or for every map: `edit` rows hold each field's `to` (and `from` when the line names the value it replaces) and the block lines; `patch` (a tag-delta), `override` (a `replaces`) and `added` rows name the asset; `forked` marks an item that names maps. Scoped field rows list the source maps holding that tag in `levels`. The top-level `levels` lists the maps the package changes. With `map`, the whole set is built over that map and `conflicts` holds the conflict table's rows (a package off for the level with the reason, a field or an asset a later package takes), `involves` marking the ones that name this package; Problems lists them under `package` until the level is diffed again",
        r#"{"id?":"string","map?":"string"}"#,
        r#"{"id":"string","map":"string|null","assets":"[{asset,item,item_asset,change: edit|patch|override|added,maps,forked,levels?,fields?,blocks?,was?,replaces?}]","counts":"{edit,patch,override,added,forked}","levels":"[string]","built":"boolean","conflicts":"[{map,kind: refused|override,package,why,involves,other?,tag?,path?}]","problems":"[string]"}"#,
        r#"{"id":"kit-test"}"#,
    ),
    def(
        m::CHANGE_LIST,
        "A package's history (`package`, else the package new changes join): its journal's changes, newest first, without their rows. Each has its id (`c-0001`), name, time (UTC), author (`owner`, or the socket caller: `agent`, `agent:<session>`, `chat`, `director`), the change it reverts or the package it moved rows from or to, the tags (`keys`) and files it touched and its row count. `by` keeps one author's changes (`agents`: every author but `owner`); `tag` keeps the changes that touched that tag. `total` counts every change. A package with no journal has none",
        r#"{"package?":"string","by?":"string (an author, or agents)","tag?":"string (<group>:<path>)"}"#,
        r#"{"package":"string","changes":"[{id,name,at,by,reverts?,moved_from?,moved_to?,keys,files,count}]","total":"integer"}"#,
        r#"{"package":"kit-test"}"#,
    ),
    def(
        m::CHANGE_READ,
        "One change of a package's journal with its rows: `field` rows (the patch, the tag `key`, the `field`, `maps`, and its `disc`, `before` and `after` values; no `before` is a field the package did not hold, no `after` a line taken out), `patch` rows (a whole patch `add`, `replace` or `remove`, kept whole in `before` and `after`) and `file` rows (a package file `add`, `replace` or `remove`, its bytes before and after by SHA-256 with their sizes, and the manifest `item` it added or took out)",
        r#"{"id":"string (c-0001)","package?":"string"}"#,
        r#"{"package":"string","change":"{id,name,at,by,reverts?,moved_from?,moved_to?,keys,files,count,rows:[{kind: field|patch|file,...}]}"}"#,
        r#"{"id":"c-0001","package":"kit-test"}"#,
    ),
    def(
        m::CHANGE_RENAME,
        "Give a change of a package's journal a name of one line (at most 200 characters). Studio names each change from its rows; this replaces it",
        r#"{"id":"string","name":"string","package?":"string"}"#,
        r#"{"package":"string","change":"{id,name,at,by,keys,files,count,rows}"}"#,
        r#"{"id":"c-0001","name":"BR fires faster","package":"kit-test"}"#,
    ),
    def(
        m::CHANGE_REVERT,
        "Revert a change of a package's journal: each row's `before` goes back (a field's value, a whole patch, a file's bytes and its manifest entry), written and lowered as a Save is, and recorded as a new change `Reverted \"<name>\"` whose `reverts` names it. Refused (REFUSED, with why) when a later change wrote a place the change wrote (revert that one first), or a place no longer holds what the change left (a write outside the journal). With `value` in place of `id` (`change.page`'s, `p-0001/0`) that one value of the package is the game's own again, which is a new change too; the rest of its patch stays",
        r#"{"id?":"string","value?":"string","package?":"string"}"#,
        r#"{"package":"string","reverted":"string","change":"{id,name,at,by,reverts,keys,files,count,rows}"}"#,
        r#"{"id":"c-0001","package":"kit-test"}"#,
    ),
    def(
        m::PACKAGE_LIST,
        "The package set in load order, then the packages that are off: id, name, PackageId, origin (baked or local), dir, on or off and why, always_on, item counts by kind, scopes, whether it is the edit target and whether it is editable; the set's problems, its content hash and the edit target",
        "{}",
        r#"{"packages":"[{id,name,package_id,origin,dir?,on,why?,always_on,signed,features,items,scopes,target,editable}]","problems":"[string]","content_hash":"string|null","target":"string|null","dir":"string"}"#,
        "null",
    ),
    def(
        m::PACKAGE_READ,
        "One package: its manifest (`package`, `credit`), each item with what it builds (`builder`, `builds`, `scope`, `changes_map`, `asset`), a scoped item's saved tag fields in `edits`, its lock and its findings (what package.check says)",
        r#"{"id":"string"}"#,
        r#"{"id":"string","package_id":"string","origin":"baked|local","dir":"string|null","editable":"boolean","on":"boolean","why":"string|null","target":"boolean","package":"object","credit":"object","items":"[{index,asset,kind,source?,inputs?,tag?,maps,edits?,edits_error?,builder,builds,scope,changes_map}]","lock":"[{file,sha256}]","problems":"[{kind,message,item?,file?,line?}]"}"#,
        r#"{"id":"kit-test"}"#,
    ),
    def(
        m::PACKAGE_NEW,
        "A new empty package under <data>/packages/<id>/ with its manifest and lock. The id is lowercase letters, digits and '-', not taken (by a baked package too) and not always-on",
        r#"{"id":"string","name":"string"}"#,
        r#"{"id":"string","package_id":"string","items":"integer","dir":"string"}"#,
        r#"{"id":"mine","name":"Mine"}"#,
    ),
    def(
        m::PACKAGE_SET,
        "Set a manifest field of a local package: name, description, image, requires, after, features, or credit.<field> (authors, notes, ...). A missing or null value removes an optional field. `id` and `format` are not edited. Refused when the manifest, its files or the set (a cycle, a missing always-on rule) would not read; the old manifest stays. The lock is rewritten",
        r#"{"id":"string","path":"string","value?":"any"}"#,
        r#"{"id":"string","package_id":"string","items":"integer","path":"string","value":"any"}"#,
        r#"{"id":"kit-test","path":"description","value":"A kit for tests."}"#,
    ),
    def(
        m::PACKAGE_PATCH_ADD,
        "Save one changed field of the open map as a package patch. Set maps to all or selected map names. Supply name to create a package with this patch. Repeating the same field and scope updates its value.",
        r#"{"id":"string","name?":"string","tag":"string","path":"string","maps":"all|[string]"}"#,
        r#"{"id":"string","item":"integer","source":"string","tag":"string","path":"string","maps":"all|[string]"}"#,
        r#"{"id":"field-demo","name":"Field demo","tag":"weap:objects\\test\\blaster","path":"speed","maps":"all"}"#,
    ),
    def(
        m::PACKAGE_ITEM_ADD,
        "Add an item to a local package (`id`, else the edit target): `item` is its manifest form {kind, source?, inputs?, tag?, maps?}, put at `at` or last. Its files must already be in the package folder (no .. or absolute paths). Refused with the manifest's or the set's reason; the lock is rewritten",
        r#"{"id?":"string","item":"object","at?":"integer"}"#,
        r#"{"id":"string","package_id":"string","items":"integer","item":"integer","asset":"string"}"#,
        r#"{"id":"kit-test","item":{"kind":"data","source":"data/note.txt"}}"#,
    ),
    def(
        m::PACKAGE_ITEM_SET,
        "Set one field of an item of a local package (`id`, else the edit target): kind, source, inputs, tag or maps; a missing or null value removes an optional one",
        r#"{"id?":"string","index":"integer","path":"string","value?":"any"}"#,
        r#"{"id":"string","package_id":"string","items":"integer","item":"integer","path":"string"}"#,
        r#"{"id":"kit-test","index":0,"path":"maps","value":"all"}"#,
    ),
    def(
        m::PACKAGE_ITEM_REMOVE,
        "Remove an item from a local package's manifest (`id`, else the edit target); its files stay in the folder",
        r#"{"id?":"string","index":"integer"}"#,
        r#"{"id":"string","package_id":"string","items":"integer","index":"integer","removed":"object"}"#,
        r#"{"id":"kit-test","index":0}"#,
    ),
    def(
        m::PACKAGE_TARGET,
        "Read the edit target (the package that receives every edit), set it to a local package, or clear it. A baked package is refused. With no target, the calls that write to it write to Unsorted (`scratch`) and answer `package: \"scratch\"`",
        r#"{"id?":"string","clear?":"boolean"}"#,
        r#"{"target":"string|null","name?":"string","dir?":"string","stale?":"string","why?":"string"}"#,
        r#"{"id":"kit-test"}"#,
    ),
    def(
        m::PACKAGE_ENABLE,
        "Switch a package on or off in <data>/packages/set.toml. `core` and `ui` are always on: turning one off is refused by name. The answer lists the packages the change leaves out because they require this one, and `effect`: the maps the package's patches reach and how many are `live` and how many `reload`. The running game keeps what it has until its map is reloaded, so each of those patches waits (`package.stack` `waiting`)",
        r#"{"id":"string","on":"boolean"}"#,
        r#"{"id":"string","on":"boolean","off":"[string]","left_out":"[{package,why}]","order":"[string]","effect":"{live,reload,maps}"}"#,
        r#"{"id":"kit-test","on":false}"#,
    ),
    def(
        m::PACKAGE_ORDER,
        "Write the user's load order to set.toml: package ids, first to load first (ties the dependencies leave). An order that puts a package before one it requires or follows is refused naming both; so is an unknown or repeated id or a set that cannot be ordered",
        r#"{"ids":"[string]"}"#,
        r#"{"order":"[string]","loaded":"[string]","left_out":"[{package,why}]"}"#,
        r#"{"ids":["kit-test","pogo"]}"#,
    ),
    def(
        m::PACKAGE_CHECK,
        "What `h2 package check` says of one package (`id`, else the edit target): a missing or stale lock, a cache map, .h2tag bundle, disc file, voice dataset or model weights folder in its folder, an item with no builder, a missing or oversize source, a source its builder refuses, a requirement that is missing or off, a tag path another package adds too, and a file that is a raw resource or a tag file of the tag store (`store`)",
        r#"{"id?":"string"}"#,
        r#"{"id":"string","ok":"boolean","count":"integer","findings":"[{kind: lock|files|store|item|set|conflict, message, item?, file?, line?}]"}"#,
        r#"{"id":"kit-test"}"#,
    ),
    def(
        m::PACKAGE_BUILD,
        "Build what a package (`id`, else the edit target) and the packages it requires give a map of the open source, or every map it has an item for; nothing is written unless `out` (a folder) is given. A package that is off is refused",
        r#"{"id?":"string","map?":"string","out?":"string"}"#,
        r#"{"id":"string","maps":"[{map,scope,touched,took_ms,tags,added,changed,overrides,bytes,problems}]"}"#,
        r#"{"id":"kit-test"}"#,
    ),
    def(
        m::PACKAGE_PLAY,
        "Build the package for the selected map and launch the resulting map in ick’s game. Read game.status for the launch. An external pairing loads the level by name and must share the package set. A build with errors or no applicable changes is refused.",
        r#"{"id":"string","map":"string"}"#,
        r#"{"id":"string","map":"string","build":"object","game":"any"}"#,
        r#"{"id":"kit-test","map":"example"}"#,
    ),
    def(
        m::PACKAGE_EXPORT,
        "Export a local package manifest, lock, and named files to a new folder; an `out` that ends in `.h2pkg` is one archive file instead (its manifest, lock, patch list and named files: text and our own sources, a few KB), written outside any Git checkout and replaced if it is there. Refused for a file a package may not hold or a file the tag store holds",
        r#"{"id":"string","out":"string"}"#,
        r#"{"id":"string","out":"string","files":"integer","bytes?":"integer"}"#,
        r#"{"id":"export-example","out":"$OUT/export-example"}"#,
    ),
    def(
        m::PACKAGE_PICTURE,
        "Give a local package its picture: the PNG or JPEG at `file` (at most 512 KB), copied into the package, or with `view: true` what the open map's view shows. `clear: true` takes the picture off. REFUSED in words for a file that is not a picture or is over the size",
        r#"{"id":"string","file?":"string","view?":"boolean","clear?":"boolean"}"#,
        r#"{"id":"string","package_id":"string","items":"integer","image?":"string"}"#,
        r#"{"id":"mine","file":"$OUT/picture.png"}"#,
    ),
    def(
        m::PACKAGE_SHARE_CHECK,
        "Whether a package can be shared through Live, sending nothing. `said` is everything found, in words: one with `stops` keeps it here (Unsorted, nothing in it, built from the player's own disc, one of the game's own files, a file no package may hold, an item that does not build, signed out), one without is worth knowing (edits not saved yet, no picture, no description, models need an admin's approval, packages it needs). `fix` is what puts it right and `item` the item it is about. `form` is `files`, or `recipe` when what goes is how others build it from their own disc. What only Live knows (its retail list, what an admin took down, who may share models) is said by package.share",
        r#"{"id":"string"}"#,
        r#"{"id":"string","name":"string","ready":"boolean","form":"files|recipe","package_id":"string|null","files":"integer","bytes":"integer","gamertag":"string|null","said":"[{stops,words,fix:sign_in|save|item|words|null,item}]"}"#,
        r#"{"id":"mine"}"#,
    ),
    def(
        m::PACKAGE_SHARE,
        "Share a package through Live as the signed-in account: every file, then the signed document that names them. The owner's call, never the assistant's: everyone on Live can install it. REFUSED with every reason package.share.check has, one a line, before anything is sent, or with Live's own. Waits for Live, which takes about one file every two seconds past the first twenty. Sharing the same package again sends nothing and answers `created: false`; one with other contents goes beside the older one. REFUSED when only its title, description, picture or credit changed: package.share.words sends the first three",
        r#"{"id":"string"}"#,
        r#"{"id":"string","package_id":"string","name":"string","created":"boolean"}"#,
        r#"{"id":"mine"}"#,
    ),
    def(
        m::PACKAGE_SHARE_WORDS,
        "Send the title, description and picture that are newer here than on Live, for a package the signed-in account shared, and nothing else: what is in it, its id there and the day it was shared stay as they are. The owner's call, never the assistant's. `sent` is which of `title`, `description` and `picture` went, and is empty when Live has them all. The credit never goes this way. REFUSED with every reason package.share.check has, when Live does not have the package as it is here (package.share sends it), or with Live's own",
        r#"{"id":"string"}"#,
        r#"{"id":"string","package_id":"string","name":"string","sent":"[title|description|picture]"}"#,
        r#"{"id":"mine"}"#,
    ),
    def(
        m::PACKAGE_SHARED,
        "What Live has of a package the signed-in account shared: `nothing`, the `same` as here since `at`, the same contents with other `words` than here (`newer`: which of `title`, `description`, `picture` and `credit`), or only `older` ones (`count`, the last at `at`). Reads Live's list. REFUSED when signed out or Live is unreachable",
        r#"{"id":"string"}"#,
        r#"{"id":"string","package_id":"string|null","on_live":"nothing|same|words|older","at?":"string","newer?":"[title|description|picture|credit]","count?":"integer","words":"string"}"#,
        r#"{"id":"mine"}"#,
    ),
    def(
        m::PACKAGE_STACK,
        "The package stack of the global bar: every package in load order (the ones that are on first, then those that are off) with its switch, why it is off, whether it is built in, always on or the write target, and how many of its patches are on; the fields two packages set over maps they share (`overrides`: the later package wins, the loser is named on both patches); and the changes the running game does not have until its map is reloaded (`waiting`: a package or patch turned on or off, or a patch that is `reload`). `write_target` is the package edits go to, `scratch` when none is chosen",
        "{}",
        r#"{"write_target":"string","packages":"[{id,name,on,why,builtin,always_on,target,patches:{on,total}}]","overrides":"[{tag,path,winner:{package,patch},loser:{package,patch}}]","waiting":"[{package,patch,effect}]","waiting_count":"integer"}"#,
        "{}",
    ),
    def(
        m::PACKAGE_MOVE,
        "Move a package `by` places in the load order (negative: earlier; later packages win a field). An order that puts a package before one it requires is REFUSED naming both. The answer is `package.order`'s with `effect`: the maps the package's patches reach, how many are `live` and how many `reload`; each waits on a reload of the map",
        r#"{"id":"string","by":"integer"}"#,
        r#"{"order":"[string]","loaded":"[string]","left_out":"[{package,why}]","effect":"{live,reload,maps}"}"#,
        r#"{"id":"kit-test","by":-1}"#,
    ),
    def(
        m::CHANGE_ROWS,
        "A local package's rows, as its page shows them: its patches by tag (`row` is the patch id) and its items no patch lowers to (`row` is `item:<source>`). `package` defaults to the working package, else Unsorted (`scratch`)",
        r#"{"package?":"string"}"#,
        r#"{"package":"string","name":"string","tags":"[{tag,name,on,rows:[{row,what,reach,on}]}]","items":"[{row,kind,name,maps}]"}"#,
        r#"{"package":"scratch"}"#,
    ),
    def(
        m::CHANGE_MOVE,
        "Move rows (`change.rows`' row ids) from one local package to another, `to`, or to a package made from `new_name`: a patch's lines are filed in the other package as Save files a draft, an item moves whole with its files. A row that cannot move stays with why in `left`; the rest move. Both packages say the move in the Log",
        r#"{"from":"string","to?":"string","new_name?":"string","rows":"[string]"}"#,
        r#"{"from":"string","to":"string","rows":"integer","patches":"[string]","left":"[{row,why}]"}"#,
        r#"{"from":"scratch","to":"br","rows":["p-0001"]}"#,
    ),
    def(
        m::CHANGE_PAGE,
        "Read or set what is shown and picked in Package and its Saved entries in History. `view` `files` shows the package's items, `sharing` opens its Live listing and checks, and `history` opens Saved entries in History. Set `comparison` to line, beside or blink, `list` to choose between cards and rows, `find` to narrow by words, and `by` to filter saved entries by author. `pick` takes row ids, `thing` picks a card, and `entry` opens a saved entry in History. An empty `thing` or `entry` clears that pick. While a package's page is in front, it shows that package. Each card in `things` has its rows, values alongside the game's, and the state of its picture. `change.revert` restores one value by its id, and `fixed` explains when that value goes with the whole change. Each row says what fields it sets, whose value wins when other packages set them, which levels skip it and why, and whether it waits for a reload. `saves_here` says whether new saves go to this package",
        r#"{"package?":"string","view?":"changes|history|levels|files|sharing","comparison?":"line|beside|blink","list?":"boolean","find?":"string","by?":"anyone|you|agents","pick?":"[string]","thing?":"string","entry?":"string"}"#,
        r#"{"package":"string","name":"string","saves_here":"boolean","unsaved":"integer","view":"string","comparison":"string","list":"boolean","find":"string","by":"string","picked":"[string]","thing":"string|null","things":"[{thing,name,kind,rows,values:[{value,name,game,package,fixed}],picture}]","entry":"string|null","count":"integer","tags":"[{tag,name,rows:[{row,on,levels,sets:[{words,path,game,package}],over:[{field,package,wins}],skipped:[{level,why}],waits}]}]","items":"[{row,kind,name}]","entries":"[{id,name,by,at,levels}]","error":"string|null"}"#,
        r#"{"package":"scratch","view":"changes","pick":["p-0001"]}"#,
    ),
    def(
        m::CHANGE_TIMELINE,
        "Read the History list or pick an entry to compare. Set comparison to line, beside or blink. Picking leaves look-back mode. No changes are applied.",
        r#"{"pick?":"string","comparison?":"line|beside|blink","find?":"string"}"#,
        r#"{"entries":"[{key,title,when,waiting,save_point,package}]","picked":"string|null","comparison":"string","find":"string"}"#,
        r#"{}"#,
    ),
    def(
        m::CHANGE_DISC,
        "A package against the disc (`package`, else the package new changes join), for every level it reaches or for one `level`: the tag fields that end up other than the disc's, with both values, the other changes that reach the level, and the changes the level skips with why. `row` is the change (`change.rows`). `tree` says whether the tag tree was read: without it only the open level and those the changes name are known, and no value was checked. `off` counts the changes that are turned off",
        r#"{"package?":"string","level?":"string"}"#,
        r#"{"package":"string","tree":"boolean","off":"integer","errors":"[string]","levels":"[{level,fields:[{row,tag,name,path,disc,package}],others:[{row,name,what}],skipped:[{row,name,what,why}]}]"}"#,
        r#"{"package":"scratch"}"#,
    ),
    def(
        m::PACKAGE_IMPORT_CHECK,
        "Read a `.h2pkg` and say what turning it on would do, writing nothing (the preflight): the package, the patches that apply, are skipped by their guard (`skipped`: map, patch, the value the map holds) or lack their tag (`lacking`) over this tree's maps, the packages it requires that are not here, and whether it replaces a package of that id. REFUSED for a file that is not an archive, fails a hash, holds a path out of the package or a kind a package may not hold, has a lock that is not for its files, a patch list that does not read, or an id that is a built-in package. The archive then waits for `package.import`",
        r#"{"path":"string"}"#,
        r#"{"path":"string","package":"{id,name,files,patches,requires,exists}","summary":"string","tree":"boolean","patches":"integer","maps_applied":"integer","skipped":"[{map,patch,why}]","lacking":"[{map,patch}]","requires_missing":"[string]","replaces":"boolean"}"#,
        r#"{"path":"$OUT/import-example.h2pkg"}"#,
    ),
    def(
        m::PACKAGE_IMPORT,
        "Write the archive `package.import.check` read as a local package. It is off in the set until `package.enable` turns it on. A package of the same id is replaced only with `replace`. With the tree's maps present its patches are built again over them (`relower` says when that failed)",
        r#"{"path?":"string","replace?":"boolean"}"#,
        r#"{"id":"string","name":"string","on":"boolean","dir":"string","relower?":"string"}"#,
        r#"{"path":"$OUT/import-example.h2pkg"}"#,
    ),
    def(
        m::PROBLEMS_LIST,
        "The Problems panel's list, read again: every source or one. `check` is check.run's models and sounds, `ui` is ui.check, `hud` is hud.check and the HUD kit's, `package` is the manifest checks over the packages under <data>/packages/, `build` is what the game's package set refuses to load and background job diagnostics (area jobs); the open script's diagnostics are `check` rows of area `scripts`, with their `line` and `col`. `asset` (an asset id) keeps the rows about that asset, as the count on the header's Check is. For a package item it refreshes package checks and open-script diagnostics. Worst first; each row names what opens it (`asset`: a tag, a package or an item; `field`; or the `tool` that holds a screen or a HUD). A check that cannot run is under `skipped`",
        r#"{"source?":"check|ui|hud|package|build|ground|xbox","asset?":"string","select?":"string (code prefix of a finding to select in the pane)"}"#,
        r#"{"problems":"[{source,area,code,severity,message,target,path?,asset?,field?,tool?,line?,col?}]","counts":"{error,warning,note,total,by_source:{source:integer}}","ran":"[{source,check,findings}]","skipped":"[{source,check,why}]","selected?":"object (with select, unavailable with asset)"}"#,
        r#"{"source":"package"}"#,
    ),
    def(
        m::WORKSPACE_STATUS,
        "The tag workspace: the tree (root, maps, lossy counts), the plan's stale parts, an extraction in progress, the last one's outcome, the sizes of everything it holds, and whether the start page shows. `sizes` is null while `measuring` is true: a thread walks the files, so ask again",
        "{}",
        r#"{"root":"path","has_tree":"boolean","tree":"{maps,mappack_maps,h2x_maps,tags,lossy,refused,variants,extractor,format}|null","disc":"path|null","mappack":"path|null","stale":"{reset,maps:[{map,set,why,groups}]}|null","extracting":"{disc,mappack,root,maps_total,maps_done,last}|null","last":"object|{error}|null","sizes":"{tree,layers,projects,outputs,total}|null","measuring":"boolean","index":"{state:none|building|ready|failed,maps_done?,maps_total?,maps?,tags?,files?,problems?,error?}","start_page":"boolean"}"#,
        "null",
    ),
    def(
        m::WORKSPACE_EXTRACT,
        "Run the plan against the disc (an image, a .map or a folder of maps; the recorded one, H2_DISC or disc/halo2.iso when not given) and extract every map, or only `maps` of it, with the Map Pack's maps (the open one, the recorded one, the one with the disc or the installed copy) after the disc's; `root` sets the tree's root (refused inside a Git checkout). Progress in workspace.status",
        r#"{"disc?":"string","maps?":"[string]","verify?":"boolean","root?":"string"}"#,
        r#"{"disc":"path","mappack":"path|null","root":"path","maps":"[string]","verify":"boolean"}"#,
        r#"{"disc":"$DISC"}"#,
    ),
    def(
        m::WORKSPACE_PRUNE,
        "Remove what the workspace no longer needs: raw resources no tag file or manifest names, authored layers (<data>/workspace/generated/) no project's stack asks for, and build caches unused for a week; when the projects' layers cannot be worked out every layer is kept and generated_why says why; `dry_run` reports without removing. It is read on a thread, and answered when it is done",
        r#"{"dry_run?":"boolean"}"#,
        r#"{"dry_run":"boolean","raw_removed":"integer","raw":"[hash]","generated_removed":"[string]","generated_kept":"[string]","generated_why":"string|null","caches_removed":"[{name,unused_days}]","outputs_removed":"[string]","bytes":"integer"}"#,
        r#"{"dry_run": true}"#,
    ),
    def(
        m::NODE_RESOLVE,
        "The graph's node at an address (docs/apps/studio/agent-api/agent-api-workspace.md, \"The graph\"): `map:<stem>`, `tag:<group>:<path>`, `tag:<group>:<path>@<map>` (one map's copy), `tag:<group>:<path>#<part>`, `raw:<sha256>`. Read from the Index over the tags tree, which is built on a thread on first use (NOT_YET with its progress until it is ready; workspace.status has it under `index`). An address that is well formed and not in the tree answers `exists: false`; text that is no address is INVALID_PARAMS. `address` is the canonical text. A tag answers its `variants` (each copy, as the file name or null, with the maps reading it); `place:`, `cine:`, `script:`, `rules:`, `pkg:`, `patch:` and `game:` parse, answer `indexed: false` and are not held yet",
        r#"{"address":"string"}"#,
        r#"{"address":"string","kind":"map|tag|resource|raw|place|cine|script|rules|pkg|patch|game","exists":"boolean","indexed":"boolean","group?":"string","path?":"string","map?":"string","part?":"string","part_checked?":"boolean","in_map?":"boolean","variants?":"[{variant,hash,count,maps}]","reach?":"integer","tags?":"integer","scenario?":"string|null","set?":"string","held_by?":"integer","note?":"string"}"#,
        r#"{"address":"map:alpha"}"#,
    ),
    def(
        m::NODE_LINKS,
        "A node's edges, both ways (docs/apps/studio/agent-api/agent-api-workspace.md, \"The graph\"): `uses` is what it points at, `used_by` what points at it, each grouped by edge (`uses` tag to tag, `holds` tag to raw resource, `in` tag to map) then by the type of the other end (a tag's group, `raw`, `map`), as `{count, items}` with the first `limit` addresses of each. A tag address with `@<map>` is that map's copy: its own file's edges, and the referrers that map holds. A map's `used_by.in` is its tags; a raw's `used_by.holds` is the tags holding it",
        r#"{"address":"string","direction?":"uses|used_by|both","edge?":"uses|holds|in","limit?":"integer (per group; default 50)"}"#,
        r#"{"address":"string","uses?":"{edge:{type:{count,items:[address]}}}","used_by?":"{edge:{type:{count,items:[address]}}}"}"#,
        r#"{"address":"map:alpha","limit":5}"#,
    ),
    def(
        m::NODE_REACH,
        "Which maps hold a node (docs/apps/studio/agent-api/agent-api-workspace.md, \"The graph\"): a tag's maps, by path, one row for every map that holds it, with its variants (`variants`: one per content the maps read, the catalogue's asset when there is a current one, else the file; `variant` is the first file as its name or null for the main file, `hash` the asset, `count` the maps sharing it, and `maps` them); a map is its own reach; a raw resource's maps are those of the tags holding it. `count` of `total` maps in the tree. A node not in the tree is `exists: false` with no maps",
        r#"{"address":"string"}"#,
        r#"{"address":"string","exists":"boolean","maps":"[string]","count":"integer","total":"integer","variants?":"[{variant,hash,count,maps}]"}"#,
        r#"{"address":"tag:weap:objects\\weapons\\rifle"}"#,
    ),
    def(
        m::NODE_PEEK,
        "What a click on a node would open, read without moving the chain (docs/apps/studio/frame.md, \"Peek\"): its chip, the bench it opens in, where it is (`in`: maps and variants), whether the open level holds it (`here`), who changes it, and the edit strip an edit would use. `from` is `level` or `repository` (the chain's own scope when omitted). Needs the Index like node.resolve (NOT_YET while it builds); a node that is well formed and not in the tree peeks with `reach: null`",
        r#"{"address":"string","from?":"level|repository"}"#,
        r#"{"address":"string","mark":"string","type":"string","name":"string","path":"string|null","group":"string|null","opens_in":"string","in":"string","here":"{map,holds}|null","origin":"string","changed_by":"[string]","edit":"string|null","edit_strip":"{package,maps,scope,level_scoped,applies,of,text}|null","chip":"Chip","actions":"[string]","thumb":"boolean"}"#,
        r#"{"address":"tag:bitm:objects\\pixels"}"#,
    ),
    def(
        m::CHAIN_GET,
        "The chain (docs/apps/studio/frame.md, \"Chain\"): Here (the open level, or none) then each hop with its chip, bench tab, selection and edit scope; `cursor` is the link whose bench shows (null: Here alone). Chips carry no reach until the Index is ready; the global bar's parts are under `global`",
        "{}",
        r#"{"here":"{map|null}","links":"[{index,address,chip,tab,selection,scope}]","cursor":"integer|null","bench":"{index,address,chip,tab,selection,scope,edit_strip}|null","can_back":"boolean","can_forward":"boolean","layout":"{library,here,here_by,drawer,level_tab,tags}","global":"{edit_target,package_default,write_target,waiting,game}"}"#,
        "{}",
    ),
    def(
        m::PATCHES_LIST,
        "The write target's patches (docs/tools/workspace/tag-workspace.md, \"Patches\"): each with its id, label, tag, op, `maps` (a class word or a list), `on`, whether it is `live` or needs a `reload`, and where it stands over the maps (`resolution`: how many apply, the variants, the maps its guard skips with why, the maps that lack the tag, and the count line). `package` is the write target, else `scratch`",
        r#"{"package?":"string"}"#,
        r#"{"package":"string","patches":"[{id,label,tag,op,maps,maps_text,on,effect,resolution?:{applies,of,variants,skipped:[{map,why}],lacks,summary,effect}}]"}"#,
        r#"{"package":"kit-test"}"#,
    ),
    def(
        m::PATCHES_PICKER,
        "The maps picker's counts for a tag, computed before anything is written: one row each for this level (when one is open), every map that has the tag, multiplayer and campaign, and the list in `maps` (as `choose`): how many maps apply, how many variants, the maps the guard skips (and the field's value there), the maps that lack the tag. The counts are for `patch`, else the write target's first patch of the tag, else a probe with no guard. Needs the Index (NOT_YET while it builds)",
        r#"{"tag":"string","package?":"string","patch?":"string","maps?":"string|[string]"}"#,
        r#"{"tag":"string","package":"string","patch":"string|null","rows":"[{key,label,maps,applies,of,variants,skipped,lacks,summary,effect}]","chosen":"string|null","variants":"[{variant,count,maps}]","effect":"string"}"#,
        r#"{"tag":"weap:objects\\weapons\\rifle","package":"kit-test"}"#,
    ),
    def(
        m::PATCHES_ADD,
        "Write one field as a `set` patch in the write target (else `scratch`), over `maps` (a class word or a list of map names; omitted: the bench's scope, the open level only, else every map that has the tag). The same field of the same maps updates its patch. `from` is the value the field must hold for the patch to apply (a map that holds another value keeps it, and the receipt says why). REFUSED for a field the tag's definition lacks; the package's items are rebuilt behind",
        r#"{"tag":"string","path":"string","value":"any","from?":"any","maps?":"string|[string]","package?":"string","label?":"string"}"#,
        r#"{"package":"string","patch":"{id,tag,op,maps,on,effect,resolution}|null","receipt":"{maps,applies,skips,off}"}"#,
        r#"{"tag":"itmc:objects\\test\\example_kit","path":"respawn_time","value":12,"maps":["alpha"],"package":"kit-test"}"#,
    ),
    def(
        m::PATCHES_RESCOPE,
        "Rewrite the `maps` of a patch: widen or narrow it later. The edit is not redone; the maps it leaves return to what the layers below give, and the package's items are rebuilt behind",
        r#"{"id":"string","maps":"string|[string]","package?":"string"}"#,
        r#"{"package":"string","patch":"{id,tag,op,maps,on,effect,resolution}|null","receipt":"{maps,applies,skips,off}"}"#,
        r#"{"id":"p-0001","maps":["beta"],"package":"kit-test"}"#,
    ),
    def(
        m::PATCHES_REVERT,
        "Take a patch out of the write target: its maps return to what the layers below give. Any patch reverts at any time",
        r#"{"id":"string","package?":"string"}"#,
        r#"{"package":"string","reverted":"{id,tag,op,maps,on,effect}|null","left":"integer","receipt":"{maps,applies,skips,off}"}"#,
        r#"{"id":"p-0001","package":"kit-test"}"#,
    ),
    def(
        m::PATCHES_TOGGLE,
        "Turn a patch on or off; off, it applies to no map and the receipt lists it under `off`",
        r#"{"id":"string","on":"boolean","package?":"string"}"#,
        r#"{"package":"string","patch":"{id,tag,op,maps,on,effect,resolution}|null","receipt":"{maps,applies,skips,off}"}"#,
        r#"{"id":"p-0001","on":false,"package":"kit-test"}"#,
    ),
    def(
        m::PATCHES_RECEIPT,
        "The build receipt of a package's patches: for each map the patches that apply (`applies`), those its guard skips (`skips`, with why) and those whose tag it lacks (`lacks`), and the patches that are off. Computed from the same resolution the items are lowered from, so it lists what the build gets",
        r#"{"package?":"string"}"#,
        r#"{"package":"string","counts":"{maps,applies,skips,off}","receipt":"{maps:{map:{applies:[string],skips:[{patch,why}],lacks:[string]}},off:[string]}"}"#,
        r#"{"package":"kit-test"}"#,
    ),
    def(
        m::CHAIN_OPEN,
        "Open `address` on a fresh chain (one link) and show its bench; with `follow` it is one hop instead: a link added after the bench in front (an address already on the chain up to the cursor only updates its `tab` and `selection`). `tab` is `primary` or, on a tag, data, bytes, live, changes. The scope of the link's edits is `scope` (`level`: the open level only, `repository`: every map), else the bench in front's, else the open level's when the hop starts at Here. REFUSED for an address not in the tree (an address of a kind the Index does not hold yet is taken as is). A tag of the open level opens at once; any other needs the Index (NOT_YET while it builds, or held until it is ready for a client that asked for progress)",
        r#"{"address":"string","follow?":"boolean","tab?":"string","selection?":"string","scope?":"level|repository"}"#,
        r#"{"hopped":"boolean","cursor":"integer","link":"{index,address,chip,tab,selection,scope}"}"#,
        r#"{"address":"tag:weap:objects\\weapons\\rifle"}"#,
    ),
    def(
        m::CHAIN_BACK,
        "Back along the chain: one link, or to link `to` (-1 for Here). Nothing closes: the links stay and chain.forward returns; the bench of the link reached shows with the tab and selection it was left in. REFUSED at Here",
        r#"{"to?":"integer (a link index behind the cursor, or -1 for Here)"}"#,
        r#"{"cursor":"integer|null","bench":"link|null"}"#,
        "{}",
    ),
    def(
        m::CHAIN_FORWARD,
        "One link forward after a back (Cmd+]). REFUSED with none ahead",
        "{}",
        r#"{"cursor":"integer","bench":"link"}"#,
        "{}",
    ),
    def(
        m::CHAIN_CLOSE,
        "Close link `index` and the links past it (a middle-click or Close on a chain link). A cursor on or past it moves to the link before, or to Here. REFUSED for no such link or if the close would remove Home",
        r#"{"index":"integer"}"#,
        r#"{"cursor":"integer|null","links":"integer","bench":"link|null"}"#,
        r#"{"index":0}"#,
    ),
    def(
        m::CHAIN_LAYOUT,
        "The Library, the World tool, the divider and the drawer: `library` {open, width, scope} opens, sizes or scopes the Library pane of the page in front (scope scenario, all, changed or favourites; width null for its usual one; the answer carries `library`); `level_tab` shows a tool of the World beside the level viewport (outliner, environment, geometry, encounters, playtest, scripts, cinematics, sky); `here` sets Here's share of the window against the Bench (75, 50 or 20, as ` steps them), `drawer` opens a drawer tab (problems, jobs, changes, limits, review, console, chat) or closes it with \"\"; `tags` narrows the open level's tags that this answers: `types` the type chips on (bitmap, model, shader, biped, weapon, vehicle, equipment, projectile, scenery, effect, particle, sound, animation, collision, structure; [] is All), `text` words matched against the path, `uses` a tag whose referrers alone are listed and whose placements the viewport outlines (null lists every tag); `maps`, `mode`, `group_by` and `results` narrow and arrange the Library's own list. Answers the layout, with the groups of the level's tags when a level is open; chain.get carries it as `layout`",
        r#"{"library?":"{open?:boolean,width?:number|null,scope?:scenario|all|changed|favourites}","here?":"75|50|20","drawer?":"string","level_tab?":"string","tags?":"{types?:[string],text?:string,uses?:tag id or name|null,maps?:[string],mode?:only_in|shared_by,group_by?:folders|type|objects,results?:list|tree,find?:string}"}"#,
        r#"{"library":"{open,width,scope}","here":"integer","drawer":"string|null","level_tab":"string|null","tags":"{types,text,uses,maps,mode,group_by,results,found:{words,shown,total,first:[string],ms}|null,groups?:[{group,label,count,first}],shown?,total?}"}"#,
        r#"{"here":20,"drawer":"console"}"#,
    ),
    def(
        m::LAYOUT_GET,
        "The panes around the current document. `screen` identifies the saved layout. Each pane has a place (left, right, below or foot), whether it moves, whether it is open and docked, and its rectangle if shown last frame. `pane_sizes` and `put_away` describe each place. The window shares the drawer (problems, jobs, changes, limits, review, console or chat) across pages. `world_mode` selects a level tool and `world_beside` controls the World pane on Structure. Side settings, regions and panels report workspace state. Use `panes` for the current Window menu.",
        "{}",
        r#"{"workspace":"map|repository","library":"{open,width,scope}","locked":"boolean","side":"left|right","side_open":"boolean","side_width":"number|null","drawer":"string|null","drawer_height":"number|null","world_mode":"string|null","world_beside":"boolean|null","regions":"[{id,panel,rect}]","panels":"[{id,label,region,open,shown,rect}]","screen":"string","panes":"[{id,label,place,moves,open,docked,shown,rect}]","pane_sizes":"{left,right,below,foot}","put_away":"[place]"}"#,
        "null",
    ),
    def(
        m::LAYOUT_SET,
        "Arrange the current screen by pane id. `panes` moves a pane to left, right, below or foot, or sets it open or closed. `pane_sizes` sets points by place (null resets), and `put_away` folds or restores a place. Library and drawer settings control those panes. Side settings are stored with the workspace. `world_mode` selects a level tool. On a raw Halo 1 level, encounters opens Characters and cinematics opens Camera tracks. `world_beside` controls the World pane on Structure. Invalid requests change nothing. A locked layout refuses moves and resizing. Returns layout.get.",
        r#"{"library_open?":"boolean","library_width?":"number|null","side?":"left|right","side_open?":"boolean","side_width?":"number|null","drawer?":"problems|jobs|changes|limits|review|console|chat|null","drawer_height?":"number|null","panes?":"{id: left|right|below|foot|open|closed}","pane_sizes?":"{place: number|null}","put_away?":"{place: boolean}","world_mode?":"string","world_beside?":"boolean|null"}"#,
        r#"{"workspace":"map|repository","library":"{open,width,scope}","locked":"boolean","side":"left|right","side_open":"boolean","side_width":"number|null","drawer":"string|null","drawer_height":"number|null","world_mode":"string|null","world_beside":"boolean|null","regions":"[{id,panel,rect}]","panels":"[{id,label,region,open,shown,rect}]","screen":"string","panes":"[{id,label,place,moves,open,docked,shown,rect}]","pane_sizes":"{left,right,below,foot}","put_away":"[place]"}"#,
        r#"{"pane_sizes":{"left":340},"drawer":"problems","world_mode":"environment"}"#,
    ),
    def(
        m::DOC_LIST,
        "Every document: each tool's, then each open tag tab's (its own undo stack); open, its name, dirty, undo and redo",
        "{}",
        r#"[{"doc":"map|playlists|ui|... or a tag tab's group:path","open":"boolean","name":"string|null","dirty":"boolean","can_undo":"boolean","can_redo":"boolean","path?":"string"}]"#,
        "null",
    ),
    def(
        m::DOC_OPEN,
        "Open a document: a map of the source (or a .map path), a level of another game (`level`: `halo3:guardian` from the tag store, built as the game builds it, the load error one line; `halo1:a10` the same from the Halo 1 import), a package, a variant (built-in, saved or new) or a playlist file (a path, default or blank; a Live admin's alone, else REFUSED with why: not_admin). Refused over unsaved edits unless discard",
        r#"{"map?":"string","path?":"string","level?":"string (<game>:<map>, halo3:guardian, halo1:a10)","package?":"string","variant?":{"builtin?":"integer","saved?":"integer","new?":"string (slayer, ctf, ...)","script?":"string (a starter's name from rules.get, or open)"},"playlists?":"string (a path, default or blank)","discard?":"boolean"}"#,
        r#"{"doc":"string","name":"string|null","log":"[string]"}"#,
        r#"{"map":"example"}"#,
    ),
    def(
        m::DOC_SAVE,
        "Save a variant, rules script or playlist as an item of the edit target (with none, Unsorted (`scratch`)). Save a map to its destination or record its edits in the edit target as patches. An asset, a material, a voice or another document in front is saved as Save in the window does, and `doc` answers which",
        r#"{"doc?":"map|variant|rules|playlists (default: the document in front)","replace_map_variants?":"boolean (playlists: save over map variants beside the file that are for another version of it)"}"#,
        r#"{"saved":"boolean","doc?":"string","path?":"string","bytes?":"integer","edit_target?":"string","log?":"[string]","reload?":"object|null"}"#,
        r#"{"doc":"map"}"#,
    ),
    def(
        m::DOC_SAVE_AS,
        "Save to a path: a map as a patched .map (never over its source, never into a Git checkout), a playlist file, a variant as a portable .h2variant",
        r#"{"path":"string","doc?":"map|playlists (default: the tool shown)","replace_map_variants?":"boolean (as doc.save)"}"#,
        r#"{"saved":"boolean","path":"string","bytes?":"integer","log":"[string]"}"#,
        r#"{"doc":"map","path":"$OUT/edited.map"}"#,
    ),
    def(
        m::DOC_DIFF,
        "What a save would write, against the document as opened: a map's patched byte runs with the fields they hold, a playlist's changed playlists, a variant's settings off their defaults",
        r#"{"doc?":"map|playlists (default: the tool shown)"}"#,
        r#"{"doc":"string","dirty":"boolean","patches?":"[{address,len,block?,index?,fields?}]","grown?":"[...]","changed?":"[...]"}"#,
        r#"{"doc":"map"}"#,
    ),
    def(
        m::DOC_UNDO,
        "Undo the document's last edit; a tag tab's id undoes in that tag's own stack. model is the models' last step, a move of their faces (model.wrap.set) with what was painted with it. strings is the texts, whatever is in front: what was there before comes back as a draft, which strings.draft.save writes",
        r#"{"doc?":"map|playlists|model|strings|... or a tag tab's id (default: the tool shown)"}"#,
        r#"{"done":"boolean","can_undo":"boolean","can_redo":"boolean","log":"[string]"}"#,
        r#"{"doc":"map"}"#,
    ),
    def(
        m::DOC_REDO,
        "Redo the document's last undone edit; a tag tab's id redoes in that tag's own stack. model is the step of the models that doc.undo took back, and strings that of the texts",
        r#"{"doc?":"map|playlists|model|strings|... or a tag tab's id (default: the tool shown)"}"#,
        r#"{"done":"boolean","can_undo":"boolean","can_redo":"boolean","log":"[string]"}"#,
        r#"{"doc":"map"}"#,
    ),
    def(
        m::DOC_CLOSE,
        "Close a document. Refused over unsaved edits unless discard",
        r#"{"doc":"map|playlists","discard?":"boolean"}"#,
        r#"{"closed":"boolean"}"#,
        r#"{"doc":"playlists","discard":true}"#,
    ),
    def(
        m::RULES_VIEW,
        "Read the disposable Rules web view's placement, responder, model versions and recent transitions",
        "{}",
        r#"{"enabled":"boolean","visible":"boolean","reason":"string","requested_bounds":"[x,y,width,height]|null","actual_bounds":"[x,y,width,height]|null","scale":"number|null","focus_owner":"string","composing":"boolean","epoch":"integer","model_version":"integer|null","mirror_version":"integer|null","lsp":"off","error":"string|null","last_save":"{target,version,epoch,count}|null","transitions":"[status with seq]"}"#,
        "{}",
    ),
    def(
        m::SHELL_TABS,
        "The document tabs in order and the one in front (null, with home true, when Home is in front): each tab's id (what doc.* takes), kind, title, the tool it shows in, its editor and `tab` (the tab it opens on: `data` as Tag data, else its kind tab) for a tag, dirty, and its own undo and redo. A tag's tab says whether it is the preview tab (`preview`) and where its edits go (`scope`: `map` for this map only, `all` for every map that uses the tag, null when the map may not write it). A pure read: it syncs nothing and starts nothing (the window's own frame keeps the tabs). `body` is the body the last frame drew under the bar (`page:home`, `scripts`, `cinematics`, `bench` or `dock`; null before any frame). `frame` is the frame's description: the front page's `key` and the `body` it draws, the last frame's body (`drawn`) and whether they `agree`, the `strip` (Home pinned first, World pinned next with a level open), the focus `history` (tab keys, least recent first) and the `mismatches` kept. Each tab answers its stable `key`",
        "{}",
        r#"{"front":"string|null","home":"boolean","library":"{open,width,scope}","body":"string|null","tool":"string","scope":"string","tabs":"[{doc,key,kind,title,tool,dirty,can_undo,can_redo,front,editor?,tab?,id?,group?,map?,preview?,scope?}]","frame":"{front,body,drawn,agrees,strip:[{key,title,pinned,front}],split,history,mismatches:{count,kept}}"}"#,
        "null",
    ),
    def(
        m::SHELL_FRONT,
        "The tab in front, `home` or a document tab's id, and the open documents in strip order preceded by `home`. With tab, bring that one forward as a click on it does: `home` shows the levels and the packages and leaves every document open; a document id shows it in its editor, as shell.focus does. The front tab picks the window's layout (`scope`, read only: no call sets it)",
        r#"{"tab?":"string (home, or a document tab's id)","doc?":"string (the same as tab)"}"#,
        r#"{"front":"string","home":"boolean","scope":"string","tool":"string","tabs":"[string]"}"#,
        "null",
    ),
    def(
        m::SHELL_STATE,
        "Each panel the window draws for the scope and tool shown, with what it shows before its own content: ready, loading (its step, the share done when known, whether it can be cancelled), empty (what goes there), error (what failed and why) or stale (out of date, or its source away: no game paired). `text` is the panel's one line and `action` the one command it offers",
        "{}",
        r#"{"scope":"string","panels":"[{panel,title,state,text?,why?,fraction?,cancel?,action?}]"}"#,
        "null",
    ),
    def(
        m::SHELL_THEME,
        "Read or save this person's Studio theme. System follows the computer.",
        r#"{"theme?":"dark|light|system"}"#,
        r#"{"theme":"dark|light|system","effective":"dark|light"}"#,
        r#"{}"#,
    ),
    def(
        m::SHELL_CAPTURE,
        "Draw the shell as it is for the open state, at `size` points (default 1440 x 900) and `scale` (1, 1.5 or 2), over `frames` settling frames, write the picture (a PNG, by default under studio/shell in the cache directory; refused inside a Git checkout) and check its geometry: `findings` lists each widget that overlaps another, is cut by its window's or the screen's edge, or lies where nothing scrolls it into view. `windows` are the panels drawn. In serve mode a current sketch is enough by default, and `settle` waits for the whole picture. In serve mode, `menu` opens a menu of the menu row in this capture only, by its title in any case. Use components to draw the native control catalogue in either density instead of the shell. In the window the picture is the window's own next frame (covered or not), at the window's size: `size`, `scale` and `frames` are not used there, and the answer is `{path, size, source: \"window\", scope, tool}` with no findings; In a serve capture `panels` lists each docked panel the frame drew with its `rect` and `width`, `items` every labelled widget with its `label`, `window` and `rect` (`items: false` leaves them out), and `body` the body drawn (as shell.tabs). the call waits for the frame (15 s at most). NO_GPU with no renderer",
        r#"{"theme?":"dark|light|system (serve only, for this picture)","size?":"[w, h]","scale?":"1|1.5|2","frames?":"integer","settle?":"boolean (serve only, default false)","settle_timeout_ms?":"1..120000 (serve only; draw until the shell is ready or the wait expires)","out?":"string (a path outside Git)","menu?":"file|edit|view|level|tag|game|animate|tools|window|help","components?":"comfortable|compact","items?":"boolean (default true)","paint?":"boolean (serve only, default false)","pose?":"{front_page?,focus?,scroll?:{target,window?,align?},folds?:[{target,window?,open}],lights?,options?,home_tab?,pick?,weapon?,colour?,shortcut?,package_move?,close_level?} (isolated serve only)"}"#,
        r#"{"path":"string","size":"[w, h]","scale":"number","scope":"string","tool":"string","body":"string|null","windows":"[{name,rect,docked,transient}]","panels":"[{id,rect,width}]","panes":"[{id,place,rect}]","items":"[{label,window,rect}]","widgets":"integer","findings":"[{kind,window,item,other,rect}]","settled?":"boolean (with settle_timeout_ms)","settle_ms?":"integer","pending?":"[string]","errors?":"[string]","paint?":"{size,text,boxes,structures} (with paint: true)","state?":"visible document and pane state (with paint or pose)","pose?":"{problems:[string]} (with pose)"}"#,
        r#"{"size":[1024,700],"scale":2,"out":"$OUT/shell.png"}"#,
    ),
    def(
        m::SHELL_OPEN,
        "Open a tag of the open map as a tab, in the editor its group gets (the scenario tag is the map's own tab), and bring it to the front. With map, that map opens first (refused over unsaved edits unless discard); a map alone brings its tab forward. `asset` takes an asset id: `voice:<id>` opens the voice document (tab `voice:<id>`, on Setup while the voice has no dataset, else Lines), `tag:<group>:<path>` opens the tag as the Library does, `item:<package>:<n>` opens a package item, `package:<id>` opens the package document and `forge:<map>:<file>` a Forge map variant. With `tab` `data` a `tag:` asset opens as Tag data: its tab shows the field panel in place of its group's editor (`editor` tag_data_panel and `tab` `data` on the tab, which otherwise names the tag's first tab) until it is opened without. With `preview` a `tag` opens in the preview tab, as a single click in a tag list does: the next preview takes its place, and an edit or opening it again without `preview` keeps it (`preview` false on the tab). `page` opens a page by its key, as shell.tabs lists it under frame.strip, and takes nothing else; it runs the menu rows' and the strip's own command, and there is one of each page, so a page already open comes forward: `home`, `games`, `world`, `scripts`, `cinematics`, the link pages `session`, `rendering`, `objects`, `devices`, `vr`, `films`, `history`, `make`, `extract`, `strings`, `fonts` and `controls`, `ui` and `hud` (open with no screen or HUD in them), an open tab's key or id, or a tool document's name (`playlists`, a Live admin's alone and else REFUSED with why: not_admin; `rules`, `game-content`, `forge`, `package`) that opens it. `tags` focuses the Library pane and keeps the front page. None needs a game, headset or screen: each page says what it is missing. An unknown key is INVALID_PARAMS with the strip's keys; a page that cannot open now (World with no level) is REFUSED",
        r#"{"asset?":"string (voice:<id>, tag:<group>:<path>, item:<package>:<n>, package:<id> or forge:<map>:<file>)","tab?":"data","page?":"string (a page key from shell.tabs frame.strip, home, or a tool document's name)","tag?":"string|integer (an id, group:path, path.group or a group with one tag)","map?":"string","discard?":"boolean","preview?":"boolean"}"#,
        r#"{"tab":"{doc,kind,title,tool,dirty,can_undo,can_redo,front,...}|null","front":"string|null","page?":"string (with page: the key in front)","home?":"boolean","library?":"{open,width,scope}","frame?":"object (with page: as shell.tabs frame)","log":"[string]"}"#,
        r#"{"tag":"itmc:objects\\test\\kit"}"#,
    ),
    def(
        m::SHELL_FOCUS,
        "Bring a tab to the front: its document shows in its editor, and Undo takes its own stack. With `at`, put its tab in that gap of the strip as well, as a drag of it does (shell.tabs `frame.strip`, 0 before the first; Home and World stay first). A page that is no document (`history`, `world`) goes by its `key` of `frame.strip`, and answers `frame` with no `tab`",
        r#"{"doc?":"string (a tab id from shell.tabs, or a key of its frame.strip)","tab?":"string (the same as doc)","at?":"integer"}"#,
        r#"{"tab":"{doc,...}|null","front":"string|null","frame?":"object","log":"[string]"}"#,
        r#"{"doc":"map"}"#,
    ),
    def(
        m::SHELL_SPLIT,
        "Two documents at once: stand a page at a side of the document with the page in front beside it, as dragging its tab there does. The front stays: naming the page in front stands the document used last at the other side. With `end`, the page in front has all the room again and the other stays open in its tab. A tag shown as its fields and a Halo 2 level can stand beside another page; the level is its picture as it was last drawn. `split.why` says why the page in front has all the room, once a frame has drawn",
        r#"{"page?":"string (a key of shell.tabs frame.strip)","side?":"string (left, right, top or foot; right)","end?":"boolean"}"#,
        r#"{"split":"{page,side,share,why}|null","front":"string"}"#,
        r#"{"page":"world","side":"left"}"#,
    ),
    def(
        m::SHELL_CLOSE,
        "Close a tab. A tool's document closes (refused over unsaved edits unless discard); a tag's tab closes and its edits stay the map's. Closing the front tab brings forward the tab used most recently, then World, then Home; a tab behind the front closes without moving it. Home is always pinned, so closing `home` is REFUSED. World is pinned while a level is open, and the scenario closes as `map`. A link page's key (`session`, `devices`, `films`, ...) as doc, tab or page takes it out of the strip, as its Close page does; the page under it shows again",
        r#"{"doc?":"string (a tab id from shell.tabs)","tab?":"string (the same as doc)","page?":"string (a link page's key)","discard?":"boolean"}"#,
        r#"{"closed":"boolean","front?":"string|null","page?":"string (a link page closed: the key in front)","frame?":"object","log":"[string]"}"#,
        r#"{"doc":"map"}"#,
    ),
    def(
        m::TAG_LIST,
        "The open map's tags, by group and a name substring",
        r#"{"group?":"string (vehi, scnr, ...)","name?":"string","limit?":"integer (default 200)"}"#,
        r#"{"total":"integer","tags":"[{id,group,name}]"}"#,
        r#"{"group":"scnr"}"#,
    ),
    def(
        m::TAG_FOLLOW,
        "Follow one reference (a tag.refs path, or its position in that list) to the tag it names",
        r#"{"tag":"string","ref":"string|integer"}"#,
        r#"{"id":"string","group":"string","name":"string|null","size":"integer"}"#,
        r#"{"tag":"scnr","ref":0}"#,
    ),
    def(
        m::TAG_NEW_FROM,
        "New from this (docs/tools/workspace/tag-workspace.md, \"New and take\"): copy tag `tag` as a new tag at `path` (same group), written as a `new` patch in the write target (else `scratch`) over `maps` (a class word or a list; omitted: the open level; INVALID_PARAMS with none open). Each map the patch applies to has its closure counted first: the tags the copy names that the map lacks, the bytes of raw resources copied and the shared-cache pointers kept, and what blocks it (a tag in no layer, one not held exactly, a sound, a group with no definition). With `preflight` nothing is written; otherwise a blocker is REFUSED, named, and nothing is written. While the levels' tags are still being read it waits, and answers once they are in (workspace.status index says how far they are)",
        r#"{"tag":"string","path":"string","maps?":"string|[string]","package?":"string","label?":"string","preflight?":"boolean"}"#,
        r#"{"package":"string","patch":"{id,tag,op,maps,maps_text,effect}","resolution":"{applies,of,variants,skipped,lacks,summary,effect}","closure":"[{map,summary,added,held,raw_bytes,ok,blockers,notes,tags:[{tag,named_by,held,raw_bytes,shared_pointers,campaign_shared}]}]","ok":"boolean","problems":"[string]","text":"string","wrote":"boolean","receipt?":"{maps,applies,skips,off}"}"#,
        r#"{"tag":"weap:objects\\weapons\\rifle","path":"objects\\weapons\\rifle_copy","maps":["nowhere"],"preflight":true}"#,
    ),
    def(
        m::TAG_TAKE,
        "Bring into (docs/tools/workspace/tag-workspace.md, \"New and take\"): take tag `tag` from map `from` (omitted: the first map that holds it as its main content) into `maps` (omitted: the open level), written as a `take` patch: the package holds the key and the donor map, never the disc's bytes, and the receiving map's build adds the tag and what it reaches that the map lacks. A map that holds the tag already is skipped, and so is every map when the donor holds only a variant of it. The closure of each applying map is counted first, as `tag.new_from` does. With `preflight` nothing is written; a blocker is REFUSED, named. It waits for the levels' tags as `tag.new_from` does",
        r#"{"tag":"string","from?":"string","maps?":"string|[string]","package?":"string","label?":"string","preflight?":"boolean"}"#,
        r#"{"package":"string","patch":"{id,tag,op,maps,maps_text,effect}","resolution":"{applies,of,variants,skipped,lacks,summary,effect}","closure":"[{map,summary,added,held,raw_bytes,ok,blockers,notes,tags:[{tag,named_by,held,raw_bytes,shared_pointers,campaign_shared}]}]","ok":"boolean","problems":"[string]","text":"string","wrote":"boolean","receipt?":"{maps,applies,skips,off}"}"#,
        r#"{"tag":"weap:objects\\weapons\\rifle","from":"alpha","maps":["beta"],"preflight":true}"#,
    ),
    def(
        m::SCENARIO_BLOCKS,
        "The placement blocks: counts, room before growing, fields, and why adding or removing is refused",
        "{}",
        r#"[{"block":"string","label":"string","count":"integer","capacity":"integer","stride":"integer","fields":"[{name,type,role,editable}]","add_refusal":"string|null","remove_refusal":"string|null"}]"#,
        "null",
    ),
    def(
        m::SCENARIO_LIST,
        "The placements of one block, or of every block",
        r#"{"block?":"string"}"#,
        r#"[{"block":"string","index":"integer","label":"string","position?":"[x,y,z]"}]"#,
        r#"{"block":"netgame_flags"}"#,
    ),
    def(
        m::SCENARIO_GET,
        "One placement: its label, object tag and every field, and what the source map gave each field (shipped: what Reset puts back; null for a placement added since the map was opened)",
        r#"{"block":"string","index":"integer"}"#,
        r#"{"block":"string","index":"integer","label":"string","tag?":"{id,group,name}","fields":"{name: value}","shipped":"{name: value}|null"}"#,
        r#"{"block":"netgame_flags","index":0}"#,
    ),
    def(
        m::SCENARIO_SET,
        "Set one field of a placement, checked first (read-only fields, ranges, palette indices, tag groups). One undo step",
        r#"{"block":"string","index":"integer","field":"string","value":"any (number, [x,y,z], {id} or null for a tag)"}"#,
        r#"{"value":"any"}"#,
        r#"{"block":"netgame_flags","index":0,"field":"position","value":[4,5,6]}"#,
    ),
    def(
        m::SCENARIO_ADD,
        "Add a placement: a copy of `like`, or a new one with the palette's first item, at `position` (default: the camera focus). Refused where the block can't grow safely. `block: \"label\"` places a ground label (ff_drop, ff_base, ff_cover, siege_site, siege_goal or siege_line, as `label`) as one netgame flag with its label, as the Scene tab's AI and objectives group does; `facing` is radians, `team` 0 or 1 (a base and a siege line), `phase` a siege line's",
        r#"{"block":"string","like?":"integer","position?":"[x,y,z]","label?":"string","facing?":"number","team?":"integer","phase?":"integer"}"#,
        r#"{"index":"integer"}"#,
        r#"{"block":"starting_locations","like":0,"position":[1,1,1]}"#,
    ),
    def(
        m::SCENARIO_MOVE,
        "Move a placement, and turn it given yaw, pitch and roll in radians (a single-facing block takes the yaw). One undo step",
        r#"{"block":"string","index":"integer","position":"[x,y,z]","ypr?":"[yaw,pitch,roll]"}"#,
        r#"{"position":"[x,y,z]"}"#,
        r#"{"block":"netgame_flags","index":0,"position":[7,8,9]}"#,
    ),
    def(
        m::SCENARIO_DELETE,
        "Delete a placement (the block's last takes its slot). Refused where something refers to entries by index",
        r#"{"block":"string","index":"integer"}"#,
        r#"{"removed":"boolean"}"#,
        r#"{"block":"starting_locations","index":1}"#,
    ),
    def(
        m::SCENARIO_DUPLICATE,
        "Duplicate a placement",
        r#"{"block":"string","index":"integer"}"#,
        r#"{"index":"integer"}"#,
        r#"{"block":"starting_locations","index":0}"#,
    ),
    def(
        m::SCENARIO_SELECT,
        "Select a placement (and frame it with focus), select a tag as the inspector's root, or clear the selection",
        r#"{"block?":"string","index?":"integer","focus?":"boolean","tag?":"string|integer"}"#,
        r#"{"selected":"{block,index}|{tag}|null"}"#,
        r#"{"block":"netgame_flags","index":0}"#,
    ),
    def(
        m::SCENARIO_GROUP,
        "A netgame flag's group: the flags that share its identifier and type family (a hill's corners, a territory, a teleporter channel's senders and receivers), what the identifier means for its type, where the flag sits in the group and the next identifier no flag of the family uses. With select, the group becomes the selection (the Properties panel's Select group)",
        r#"{"block":"netgame_flags","index":"integer","select?":"boolean"}"#,
        r#"{"type":"integer","identifier":"integer","meaning":"string","members":"[integer]","position":"integer|null","next_free":"integer","selected":"integer"}"#,
        r#"{"block":"netgame_flags","index":0,"select":true}"#,
    ),
    def(
        m::SCENARIO_FIX_FLAGS,
        "Put every netgame flag the game leaves out in play, in one undo step: a flag spawn, bomb spawn or goal gets the flags its type and team need (problems.list lists them, area flags). `fixed` is empty when there was none",
        "{}",
        r#"{"fixed":"[integer]"}"#,
        "{}",
    ),
    def(
        m::VOLUME_LIST,
        "The open map's trigger volumes as oriented boxes (corner, forward, up, full size), what each is drawn as, and the kill triggers and BSP switches that name it. With reach, each says whether a player on foot gets into it from the player starts, and why when that cannot be told; wait works the ways out first instead of answering reading",
        r#"{"kind?":"trigger|kill|bsp_switch","reach?":"boolean","wait?":"boolean"}"#,
        r#"{"volumes":"[{index,name,label,kinds,origin,forward,up,size,center,parent,world,named_by:[{kind,index,from?,to?}],reach?:{answer,says}}]","kill_triggers":"integer","bsp_switches":"integer","selected":"integer|null","error":"string|null"}"#,
        r#"{"kind":"kill"}"#,
    ),
    def(
        m::VOLUME_SELECT,
        "Select a trigger volume by index, frame it with focus, and optionally pick a face (0 back, 1 front, 2 right, 3 left, 4 bottom, 5 top). Omit index to clear",
        r#"{"index?":"integer","focus?":"boolean","face?":"integer"}"#,
        r#"{"selected":"integer|null"}"#,
        r#"{"index":0,"focus":true}"#,
    ),
    def(
        m::VOLUME_SET,
        "Give a trigger volume a new box as one undo step: forward, up and size over its own, then the corner origin or the centre (its own when neither is given). Forward and up are squared",
        r#"{"index":"integer","origin?":"[x,y,z]","center?":"[x,y,z]","forward?":"[x,y,z]","up?":"[x,y,z]","size?":"[x,y,z]"}"#,
        r#"{"volume":"{index,name,label,kinds,origin,forward,up,size,center,parent,world,named_by}"}"#,
        r#"{"index":0,"center":[102,102,3],"size":[4,4,6]}"#,
    ),
    def(
        m::VOLUME_ADD,
        "Add a trigger volume (a 2-unit cube at the camera focus unless the box is given) and select it; kill adds a kill trigger naming it in the same undo step (Make a kill volume). Refused past the block's source size while growth is off",
        r#"{"kill?":"boolean","center?":"[x,y,z]","origin?":"[x,y,z]","forward?":"[x,y,z]","up?":"[x,y,z]","size?":"[x,y,z]"}"#,
        r#"{"index":"integer","kill_trigger":"integer|null","volume":"{index,...}"}"#,
        r#"{"kill":true,"center":[0,0,2]}"#,
    ),
    def(
        m::VOLUME_LINK_KILL,
        "Make an existing trigger volume kill on entry in one undo step. Returns the new kill trigger index",
        r#"{"volume":"integer"}"#,
        r#"{"index":"integer"}"#,
        r#"{"volume":0}"#,
    ),
    def(
        m::VOLUME_LINK_BSP,
        "Link a source BSP to a destination BSP through an existing world-space trigger volume, as one undo step",
        r#"{"volume":"integer","from":"integer","to":"integer"}"#,
        r#"{"index":"integer"}"#,
        r#"{"volume":0,"from":0,"to":1}"#,
    ),
    def(
        m::VOLUME_REMOVE,
        "Remove a trigger volume or a kill trigger (the last entry takes its slot; kill triggers and BSP switches follow a moved volume). A volume a kill trigger or BSP switch names is refused, naming them, as is a source volume of a scripted map",
        r#"{"kind?":"trigger|kill","index":"integer"}"#,
        r#"{"removed":"{kind,index}","triggers":"integer","kill_triggers":"integer","selected":"integer|null"}"#,
        r#"{"kind":"kill","index":0}"#,
    ),
    def(
        m::NAMES_LIST,
        "What scripts call the open map's things: each object name with the placement it names (null: none any more), trigger volume, squad, squad group and device group, with its index and the data word a compiled script holds for it. query keeps the names that contain it, ignoring case",
        r#"{"kind?":"object|volume|squad|squad_group|device_group","query?":"string"}"#,
        r#"{"names":"[{kind,index,name,of:{block,index}|null,script_value}]"}"#,
        r#"{"kind":"object"}"#,
    ),
    def(
        m::NAMES_SET,
        "Name or rename a level thing in one undo step. For a squad or trigger volume, preview counts script references without changing the level. update_scripts changes those references in the same step as the rename. Use null to take an object's, a volume's or a device group's name off",
        r#"{"kind":"object|volume|squad|squad_group|device_group","block?":"string (object)","index":"integer","name":"string|null","preview?":"boolean","update_scripts?":"boolean"}"#,
        r#"{"name":"{kind,index,name,of,script_value}|null","references?":"{compiled,drafts,game_type}","preview?":"boolean"}"#,
        r#"{"kind":"object","block":"weapons","index":0,"name":"front_door"}"#,
    ),
    def(
        m::COLLISION_SURFACES,
        "The open map's level collision surfaces (each structure BSP's collision BSP): plane, raw flags, material, ring, and class, collision_only when no drawn triangle lies on the surface's plane over it (the invisible walls). Filter by class or BSP; offset and limit (200) page the list",
        r#"{"class?":"drawn|collision_only","bsp?":"integer","offset?":"integer","limit?":"integer"}"#,
        r#"{"bsps":"[string]","counts":"{drawn,collision_only}","matching":"integer","surfaces":"[{index,geometry,bsp,surface,class,plane,flags,breakable,breakable_surface,material,covered,area,center,ring}]","selected":"integer|null","geometry":"collision|null (the selection's kind)","errors":"[{bsp,error}]"}"#,
        r#"{"class":"collision_only","limit":10}"#,
    ),
    def(
        m::COLLISION_AT,
        "The level collision surface a ray meets first (origin and dir) or the one a point lies on (within 0.05 units of its plane, over it), and its class, whatever layers are shown; select selects it (or clears the selection on a miss)",
        r#"{"origin?":"[x,y,z]","dir?":"[x,y,z]","point?":"[x,y,z]","within?":"number","select?":"boolean"}"#,
        r#"{"surface":"{index,geometry,bsp,surface,class,...}|null","distance":"number|null","selected":"integer|null","geometry":"collision|null"}"#,
        r#"{"origin":[205,205,1],"dir":[1,0,0]}"#,
    ),
    def(
        m::COLLISION_SELECT,
        "Select a level collision surface by index (clearing the placements and the volume) and frame it with focus, or clear the selection. Read only",
        r#"{"index?":"integer","focus?":"boolean"}"#,
        r#"{"selected":"integer|null","geometry":"collision|null"}"#,
        r#"{"index":0,"focus":true}"#,
    ),
    def(
        m::COLLISION_OBJECTS,
        "The placed objects' collision: each object tag's model, coll and phmo, and every shape a placement places (coll BSPs, phmo spheres, pills, boxes and polyhedra), posed by its node's rest transform and the placement's, in world space. Filter by block and index",
        r#"{"block?":"string","index?":"integer"}"#,
        r#"{"models":"[{object,resolved,model,coll,phmo,nodes,shapes,errors}]","shapes":"[{block,index,object,kind,tag,shape,node,center,radius,edges}]","error":"string|null"}"#,
        r#"{"block":"scenery","index":0}"#,
    ),
    def(
        m::PLAYLIST_LIST,
        "The open playlist file's 16 playlists, its path and its errors, and what an entry can be given: `maps` (the levels), `game_types` (what playlist.entry_variant takes as `variant`) and `presets` (what playlist.set takes as `preset`)",
        "{}",
        r#"{"path":"string|null","dirty":"boolean","playlists":"[{playlist,title,type,sort,players,entries}]","maps":"[{map,name,file}]","game_types":"[{variant,from,usable}]","presets":"[{preset,label,era}]","errors":"[string]"}"#,
        "null",
    ),
    def(
        m::PLAYLIST_GET,
        "One playlist (0..15): its text, how many play it (`players`: {teams, fewest, most, words}, the sizes a team's when it has teams) and its entries. The game draws an entry at random by weight, `chance`; players don't vote. `map_variant` is the Forge map variant an entry plays its map as ({id, name, asset}, the last two null for one this Studio does not have), null for the map plain",
        r#"{"playlist":"integer"}"#,
        r#"{"playlist":"integer","title":"string","description":"string","sort":"string","players":"object|null","entries":"[{entry,map,level,weight,chance,variant,map_variant}]"}"#,
        r#"{"playlist":0}"#,
    ),
    def(
        m::PLAYLIST_SET,
        "Set a playlist's title or description (REFUSED, whole, for text past the file's room in UTF-8 bytes: 15 for a title, 127 for a description; never cut short), `players` (how many play it: {fewest, most} for a free for all, with `teams` the sizes of each team; the waits and party sizes follow), `preset` (fill it from a playlist.list preset, alone), `template` (make the slot a playlist of that kind), `clear: true` (remove it when the file is saved) or `restore: true` (take back a clear before Save: the playlist as it was). One undo step each",
        r#"{"playlist":"integer","title?":"string","description?":"string","players?":"{teams?,fewest,most}","preset?":"string","template?":"integer","clear?":"bool","restore?":"bool"}"#,
        r#"{"playlist":"integer","title":"string","description":"string","players":"object|null"}"#,
        r#"{"playlist":0,"title":"Agent Playlist"}"#,
    ),
    def(
        m::PLAYLIST_ENTRY,
        "Show the playlist without editing it (show), or edit its entries: add (the last entry's game type, on `map` when given), duplicate, remove, move (to), weight (1..1000), map (the level it is played on: a map id, a name or a file) or map_variant (the Forge map variant the entry plays its map as: `map_variant` an asset forge.variant.list lists or the map id playlist.get answers, and none for the map plain; a variant of another map is refused by name). One undo step",
        r#"{"playlist":"integer","op":"show|add|duplicate|remove|move|weight|map|map_variant","entry?":"integer","to?":"integer","weight?":"integer","map?":"integer|string","map_variant?":"string"}"#,
        r#"{"entries":"integer"}"#,
        r#"{"playlist":0,"op":"weight","entry":0,"weight":7}"#,
    ),
    def(
        m::PLAYLIST_ENTRY_VARIANT,
        "Give an entry a game type: `variant`, one of playlist.list's game_types, or `script`, the one open in the script editor (`open`) or a starter by name, whose variant record the entry gets",
        r#"{"playlist":"integer","entry":"integer","variant?":"string","script?":"string"}"#,
        r#"{"variant":"string"}"#,
        r#"{"playlist":0,"entry":0,"script":"open"}"#,
    ),
    def(
        m::PLAYLIST_LIVE_OPEN,
        "Open the playlists Live serves, Forge maps and all. REFUSED over unsaved playlists",
        "{}",
        r#"{"seen":"string","changes":"[{playlist,title,words}]","errors":"[string]","can_put_back":"boolean","words":"string"}"#,
        "null",
    ),
    def(
        m::PLAYLIST_LIVE_CHANGES,
        "Read what Live serves and say what the open playlists would change for everyone, playlist by playlist in words. Changes nothing. `seen` names what was read, for playlist.live.publish",
        "{}",
        r#"{"seen":"string","changes":"[{playlist,title,words}]","errors":"[string]","can_put_back":"boolean","words":"string"}"#,
        "null",
    ),
    def(
        m::PLAYLIST_LIVE_PUBLISH,
        "Serve the open playlists to everyone on Live. `seen` is what playlist.live.changes answered last; REFUSED when Live serves others by now, and for what the game would not take. What it replaces is kept for playlist.live.restore. The owner's: never the assistant's",
        r#"{"seen":"string"}"#,
        r#"{"seen":"string","changes":"[{playlist,title,words}]","can_put_back":"boolean","words":"string"}"#,
        r#"{"seen":"$SEEN"}"#,
    ),
    def(
        m::PLAYLIST_LIVE_RESTORE,
        "Serve the playlists the last publish from this Mac replaced. What this replaces is kept in their place, so a second call undoes it. The owner's: never the assistant's",
        "{}",
        r#"{"seen":"string","changes":"[{playlist,title,words}]","can_put_back":"boolean","words":"string"}"#,
        "null",
    ),
    def(
        m::COMMAND_LIST,
        "Search titles, names, tag paths and field values together. The best match comes first. Use # for tags, @ for objects, : for fields, = for values, > for commands and API actions, / for settings and ? for shortcut help. Pass `in` to search a tag's fields or `users_of` to list referring tags. A setting reports its state in `on`. A partial library may report a warning.",
        r#"{"query":"string","in?":"string","users_of?":"string","limit?":"integer"}"#,
        r#"{"entries":"[{id,kind,label,detail,shortcut,enabled,fields,field?,on?}]","warning?":"string"}"#,
        r#"{"query":">level"}"#,
    ),
    def(
        m::COMMAND_RUN,
        "Run a command.list entry by id, with the query (and `in` or `users_of`) it was listed for. Pass the form fields in params.",
        r#"{"id":"string","query":"string","in?":"string","users_of?":"string","params?":"object"}"#,
        r#"{"result":"the target method's reply or the action log"}"#,
        r#"{"id":"method:shell.front","query":">shell.front","params":{"tab":"home"}}"#,
    ),
    def(
        m::SHELL_PANEL,
        "Focus a dock panel and show its scope. The command pane lists panel ids. With pinned or size, use the pane's pin or grip settings. Changes, review-drawer and chat open at the foot of the current page; review opens History. For assistant, open Connections or an existing conversation from assistant.list without sending a message. For console, query fills the Game prompt without running it. The Playlists panels are a Live admin's: REFUSED with why: not_admin for anyone else",
        r#"{"panel":"string","connections?":"boolean","conversation?":"string","query?":"console only, a Game draft without running it","pinned?":"boolean","size?":"number or null"}"#,
        r#"{"panel":"string","scope?":"string","place?":"string","size?":"number or null","pin_queued?":"boolean or null"}"#,
        r#"{"panel":"outliner"}"#,
    ),
    def(
        m::SHELL_MENU,
        "Perform a menu item by `item`: its id or its label in any case (shell.menus lists them). A window item (a file picker, a gizmo, Play) is queued for the window's next frame (`queued`); one that changes only what ick keeps (folding the panes, locking the layout, when the game starts, the theme, the windows that ask something) runs without a window too (`ran`), and the rest are REFUSED without one. REFUSED while unavailable. A bar item (Open a level, Strings, Bake lightmaps...) runs at once (`result`). `account` answers live.status: sign in and out with live.sign_in and live.sign_out; the Codex rows (`codex-sign-in`, `codex-sign-out`, `codex-test`, `codex-status`) run their codex.* method, and `codex` answers codex.status. The level picker (`maps`) opens for shell.capture too. `play-ways` opens the menu of Play and `play-where` the box of places beside it (`opened`), for the window's next frame or shell.capture; `pick` (walk, round, watch or forge) with `play-ways` makes that way what Play does on this level and starts it. A place is picked with device.target, and only a person links a device. An unknown item is refused naming every valid id",
        r#"{"item":"string","pick?":"string"}"#,
        r#"{"queued?":"string","ran?":"string","opened?":"string","result?":"any"}"#,
        r#"{"item":"snap-grid"}"#,
    ),
    def(
        m::SHELL_MENUS,
        "List the menu items shell.menu takes: id, menu, label, shortcut, kind (window: queued for the window, or run at once without one where it changes only what ick keeps; bar: runs at once; method: its own methods) and whether it is enabled now; a switch says whether it is `on`; an item that is off carries `why`, the reason shown in the menu tooltip and the command pane. `group` is the menu's submenu or section (File > Sources, Game > Inspect). `menu` keeps one menu (a word of its name: File, View, Level, Tag, Game, Animate, Tools, Window, Help), `match` the items whose id or label holds a word. `play` is the Play bar as it reads: `words` on the button, `place` in the box beside it (`Living room, 43%` while that device is got ready, when `coming` has the percent, the seconds left where they are known and the status bar's line), `game_type` where the way takes one, and the `ways` and `places` it offers",
        r#"{"menu?":"string","match?":"string"}"#,
        r#"{"items":"[{id,menu,group?,label,shortcut,kind,enabled,why?,on?,current,methods?}]","play":"{words,place,game_type,coming:{percent,left_s,line}|null,ways:[{id,words,chosen}],places:[{id,name,state,chosen}]}"}"#,
        r#"{"menu":"file"}"#,
    ),
    def(
        m::SHELL_COMMAND,
        "Type `text` into the command pane and press Return: the first matching row runs and answers `ran` (the command.list id), `label`, `kind` and `result` (command.run's). Words that match nothing are REFUSED (`no_match`) and go nowhere; with `ask` they go to the assistant, in the conversation shown or a new one, as the pane's Ask row sends it, and answers `sent` {conversation, new, queued (an answer is under way), panel}. The reply shows in the Assistant. REFUSED too when no program answers there, and for the assistant's own socket. Empty text is INVALID_PARAMS",
        r#"{"text":"string","ask?":"bool"}"#,
        r#"{"ran?":"string","label?":"string","kind?":"string","result?":"any","sent?":"{conversation,new,queued,panel}"}"#,
        r#"{"text":"Which tags does this level use most?","ask":true}"#,
    ),
    def(
        m::SHELL_DIALOGS,
        "Every dialog and picker with whether it is open, including Bring into and New from this (`bring`). `window` marks the ones only the ick window draws. While a question about unsaved changes waits for an answer it is the first, `unsaved`, with its words (`asks`) and what is not saved (`unsaved`)",
        "{}",
        r#"{"dialogs":"[{id,label,about,open,window,asks?,unsaved?:[string]}]"}"#,
        "{}",
    ),
    def(
        m::SHELL_DIALOG,
        "Open (`open` true, the default) or close a dialog by `id` (shell.dialogs lists them), as its menu item and its Cancel do. A tool's id (make, history, shortcuts) opens or closes its page of the strip, one tab each. Open (scenarios or open-package) accepts a search query. Open and About can be drawn by shell.capture. New (new-map) takes a name, kind, starter, replacement choice and whether to bring the source's bases and weapons. map.new runs the build. `unsaved` with `open` false is Cancel on the question about unsaved changes: nothing is saved or lost, and what asked is not done. It cannot be opened (REFUSED)",
        r#"{"id":"string from shell.dialogs","open?":"boolean (default true)","fields?":"{name?,kind?,starter?,replace?,bring?} for new-map, {target?:this|xbox} for export-level (preview only), {query?,tab?:levels|tags|recent|browse} for scenarios, {query?} for command-bar or open-package, or {tag:group:path,copy?:boolean,text?:string,count?:boolean} for bring (preview only)"}"#,
        r#"{"id":"string","open":"boolean","queued":"string"}"#,
        r#"{"id":"new-map","fields":{"name":"Hill","starter":"empty"}}"#,
    ),
    planned(m::AI_ASK, "Ask a model about pictures or text, for a bench's read", r#"{"prompt":"string"}"#, "bench reads"),
    def(
        m::UI_PALETTE,
        "Search maps, tags, assets, placements and editor commands, or run an entry by its zero-based index",
        r#"{"query":"string","run?":"integer"}"#,
        r#"{"entries":"[{kind,label,detail}]","totals":"{map,tag,placement,command}","ran?":"integer"}"#,
        r#"{"query":"blaster"}"#,
    ),
    def(
        m::UI_SCREENS,
        "Our UI screens and their states (and the disc's retail screens when a disc is open)",
        "{}",
        r#"{"screens":"[{screen,states}]","retail":"[string]","pick":"{screen,state}|{retail}|null","folders":"{ours,retail,browse}"}"#,
        "null",
    ),
    def(
        m::UI_PICK,
        "Show a screen in a state (default: its first), or a retail screen by tag (with a named sample variant)",
        r#"{"screen?":"string","state?":"string","retail?":"string","sample?":"string","title?":"string","rows?":"[string] (kit.picker, kit.picker.game: the dialog's values)"}"#,
        r#"{"pick":"any","summary":"string|null"}"#,
        r#"{"screen":"$SCREEN"}"#,
    ),
    def(
        m::UI_PRESS,
        "A pad press on the screen shown (up down left right a b x y start back ...)",
        r#"{"input":"string"}"#,
        r#"{"line":"string|null"}"#,
        r#"{"input":"down"}"#,
    ),
    def(
        m::UI_WIDGETS,
        "The screen's widgets with their rects (640 by 480, top left origin) and the layout checks' findings",
        "{}",
        r#"{"widgets":"[{id,rect,...}]","findings":"[{text,ids}]"}"#,
        "null",
    ),
    def(
        m::UI_RENDER,
        "Render the screen shown to a PNG (default: the cache directory's studio/ui/; never into a Git checkout). `before` draws it without the edits. `shapes` draws it at 4:3, 16:9 and 21:9 side by side",
        r#"{"out?":"string","before?":"boolean","shapes?":"boolean"}"#,
        r#"{"path":"string","width":"integer","height":"integer","findings":"integer","cells?":"[{window,mode,at:[x,y],size:[w,h],frame:[left,top,right,bottom]}]"}"#,
        r#"{"out":"$OUT/screen.png"}"#,
    ),
    def(
        m::UI_CONSISTENCY,
        "Check our screens (or one) in every state against the design system: palette, fonts by role, title and legend places, legend format, capitals, row pitch, fit",
        r#"{"screen?":"string"}"#,
        r#"{"findings":"[{screen,state,ids,rule,text}]","checked":"integer"}"#,
        r#"{"screen":"$SCREEN"}"#,
    ),
    def(
        m::UI_COMPONENTS,
        "The design system's catalogue: each component with its role, font, colour, variants and specimen page; each layout page; the palette and fonts",
        "{}",
        r#"{"components":"[{name,role,font,colour,justify,variants,specimen}]","layouts":"[{name,kind,states}]","palette":"[{name,rgb}]","fonts":"{role:integer}"}"#,
        "null",
    ),
    def(
        m::UI_SELECT_FOLDER,
        "Show the grid of previews of a root or folder in the UI Screens tool (folder: ours/<name> or retail/<path>, as ui.screens lists under folders)",
        r#"{"folder?":"string","root?":"ours|retail"}"#,
        r#"{"browse":"{root,folder,path}","tiles":"integer","states":"boolean"}"#,
        r#"{"root":"ours"}"#,
    ),
    def(
        m::UI_SHEET,
        "Render a folder's or root's previews to one labelled contact-sheet PNG (the grid's tiles; default: the grid shown; never into a Git checkout)",
        r#"{"folder?":"string","root?":"ours|retail","states?":"boolean","columns?":"integer","out?":"string"}"#,
        r#"{"path":"string","width":"integer","height":"integer","tiles":"[{pick,name,x,y,w,h,findings,checked}]"}"#,
        r#"{"root":"ours","out":"$OUT/sheet.png"}"#,
    ),
    def(
        m::VIEW_CAMERA,
        "Read or set the viewport camera (degrees and world units), set fly speed and the lens, or frame a placement",
        r#"{"yaw?":"number","pitch?":"number","distance?":"number","target?":"[x,y,z]","focus?":{"block":"string","index":"integer"},"all?":"boolean","from?":"level|outside (the sky from a player's eyes, or over the whole level)","fly_speed?":"number (0.5..1000 units/s)","fov?":"number (30..110 degrees across 4:3, the game's measure; 70 default)"}"#,
        r#"{"yaw":"number","pitch":"number","distance":"number","target":"[x,y,z]","fly_speed":"number","fov":"number"}"#,
        r#"{"yaw":45,"pitch":30,"distance":40}"#,
    ),
    def(
        m::VIEW_LAYERS,
        "Read the viewport legend, or apply a preset, layer switches (set: false hides a kind from the picture and the pointer), marks (the Show menu: whose markers stay drawn over the clean picture; an unmarked kind is still hovered and picked, and `marked` on a row says which are), X-ray, All labels (captions for every marker, not only the hovered, the selected and the edited game type's kinds), areas (in_game: hills, goals, territories and zones in the open map's own materials, the default; simple: plain outlines; remembered between runs) and the outliner filter (the placements it matches draw in the filtered look) to the window and snapshots. diff draws the playtest layers as the difference between the shown run and another (true: its compare_to, else the baseline; or a run id; false: the result itself); refused when there is nothing to compare, and the sightlines have no difference layer",
        r#"{"set?":"{layer name: boolean}","marks?":"{marker or volume layer name: boolean}","preset?":"art|gameplay|function|collision|navigation|playtest|everything","solo?":"placement or volume layer name|null","transparent_geometry?":"boolean","xray?":"boolean","all_labels?":"boolean","areas?":"in_game|simple","filter?":"string","diff?":"boolean|run id|baseline"}"#,
        r#"{"layers":"[{name,label,group,on,marked,count,color,refused?}]","solo":"layer name|null","function":"boolean","transparent_geometry":"boolean","xray":"boolean","all_labels":"boolean","areas":"in_game|simple","filter":"string","diff":"{a,b,game_type}|null"}"#,
        r#"{"preset":"everything","set":{"fog":false},"xray":true}"#,
    ),
    def(
        m::VIEW_LIGHTING,
        "Whether Studio's 3D views show light, and the World's Lighting mode; sets either, for the window and snapshots. lit: true for light, false for base colours alone, in the World, the game's picture in Play, the Pose and Animation stages, the Model and Shader tabs, the face and a tag's model preview at once (`true` is mode game, `false` is mode flat; give one of the two). mode: game (the game's picture), or a debug look of the game's renderer: flat (no lightmap), lightmap (the lightmap on white), lightmap_density (texel density: lightmap texels a world unit as a colour ramp), collision (flat at a third). It applies to whichever picture shows (ick's own drawing outside Play, the game's in Play). A view param is INVALID_PARAMS. Neither the drawing nor the picture runs the simulation: Play does",
        r#"{"lit?":"boolean","mode?":"game|flat|lightmap|lightmap_density|collision"}"#,
        r#"{"lit":"boolean","mode":"string","modes":"[string]","debug_modes":"[string]"}"#,
        r#"{"lit":false}"#,
    ),
    def(
        m::VIEW_OBJECT_LIGHT,
        "Read or set the light and brightness shared by Studio object previews. A name from lights picks one, null restores the backdrop default: Studio on Grid or Plain and a level spot on Level. Brightness defaults to auto, or takes 25 to 400 percent by hand. Both settings are saved. Small pictures use Studio with auto brightness",
        r#"{"name?":"string (of lights, any case)|null","brightness?":"auto|number (25 to 400 percent)|null (auto)"}"#,
        r#"{"light":"string","brightness":"auto|number (percent)","brightness_used":"number (percent)|null when unlit","lights":"[{name, kind: studio|daylight|start|camera|world|saved, page, base, way, bright}]","waiting":"string|null (why the level gives none)"}"#,
        r#"{"name":"Studio","brightness":125}"#,
    ),
    def(
        m::VIEW_OBJECT_TIME,
        "The clock of what moves by itself in the pictures of an object (a glow that swings, a texture that slides), one for the Model, Material, Clip and Preview panes and the card over a tag. With nothing it reads. seconds stands it there, stopped; running runs it on from where it is, or stops it, and with both it runs from there. model.render, anim.pose, anim.sample and anim.port take their own seconds and do not go by it",
        r#"{"seconds?":"number (0 or more)","running?":"bool"}"#,
        r#"{"seconds":"number","running":"bool"}"#,
        r#"{"seconds":2.0}"#,
    ),
    def(
        m::VIEW_SNAPSHOT,
        "The World's picture as a PNG (default: the cache directory's studio/view/; never into a Git checkout): with no camera of its own and the game's picture on show, the game's frame the pane shows, at the game's size (`source: game`); with a `camera`, an ortho `projection`, or no game picture, the open map drawn offscreen (`source: studio`)",
        r#"{"out?":"string","size?":"[w,h] (default [960,540])","camera?":{"yaw?":"number","pitch?":"number","distance?":"number","target?":"[x,y,z]","clear?":"boolean (bring the eye in past what stands in front of the target)"},"projection?":"perspective|ortho (ortho: a measuring picture of the level alone, no labels or players)","axis?":"+x|-x|+y|-y|top (ortho: the direction the camera looks along, default top; top has image up toward +y)","span?":"number (ortho, required: world units across the picture's width)","clip?":{"near?":"number (ortho: world units kept in front of the target plane, default the span)","far?":"number (behind it, default the span)"},"scale_bar?":"boolean|number (ortho: draw a bar bottom left, true for a round length under a quarter of the span, or its length in world units)"}"#,
        r#"{"path":"string","width":"integer","height":"integer","camera":"object (as resolved)","renderer":"string (the renderer revision)","sha256":"string (of the PNG)","projection?":"ortho","units_per_pixel?":"number (ortho: span over width)","scale_bar?":"{length, pixels}","ground?":"string (the ground has changes this picture has not)"}"#,
        r#"{"out":"$OUT/view.png","size":[64,48]}"#,
    ),
    def(
        m::CARD_LIST,
        "The game's Halo 1 level cards (content/halo1/cards): each card's camera, whether the tag store (store, default the tags tree) has its level, its kind and where `h2 h1 cards` writes its picture. store_error: the store has the level's entry but it does not read here (in_store false)",
        r#"{"store?":"string"}"#,
        r#"{"store":"string","cards":"[{level,kind,in_store,store_error?,destinations,camera}]","problems":"[string]"}"#,
        "null",
    ),
    def(
        m::CARD_RENDER,
        "Render a Halo 1 level's menu picture: build the level from the tag store under its native sandbox, open it as the source (refused over unsaved edits unless discard) and draw its card camera (the package's, or camera) offscreen at size (default 880x828), the level alone, to out (default studio/cards/ in the cache directory; never into a Git checkout). NO_GPU with no renderer: no other picture stands in",
        r#"{"level":"string","camera?":{"level":"string","eye":"[x,y,z]","look_at?":"[x,y,z]","yaw?":"number","pitch?":"number","fov?":"number","lighting?":"string"},"out?":"string","size?":"[w,h] (default [880,828])","store?":"string","halo2?":"string (the Halo 2 disc: an image, an extracted folder or its default.xbe; the built map reads its scene palette and shared maps from it)","discard?":"boolean"}"#,
        r#"{"path":"string","width":"integer","height":"integer","level":"string","kind":"campaign|multiplayer|null","map":"string","camera":"object","native_errors?":"[{bsp,why}]"}"#,
        r#"{"level":"bloodgulch","out":"$OUT/card.png","size":[88,83]}"#,
    ),
    def(
        m::VIEW_PICK,
        "What a plain left click at `uv` (0..1 over the viewport's picture, x right, y down) would pick, tested in the viewport's order (docs/apps/studio/light-lens.md, \"Sky, clouds and sun in the viewport\"): `sun` or `moon` (their handle, within 14 points), `live` (a live object), `placement` (`block`, `index`), `volume`, `nav` (`nav`, `index`), `surface` (a collision surface's `index`), `none` (a shown surface with nothing on it: `point`), else open sky: `clouds` at 12 degrees up and higher while the map has a cloud layer (cloud fields set, or a paired game listing clouds.*), `sky` below. `select: true` does what the click does: sun, moon, sky and clouds go to the inspector's Sky, Clouds and Sun panels (`picked`), the sky and the clouds clearing the selection; anything else is selected as a click selects it and lets go of the pick. `size` is the picture's in points (default the window's aspect, 540 high). NO_DOCUMENT with no map open; INVALID_PARAMS for a uv outside 0 to 1",
        r#"{"uv":"[u,v] (0..1)","select?":"boolean","size?":"[w,h] points"}"#,
        r#"{"kind":"bar|sun|moon|live|placement|volume|nav|surface|none|sky|clouds","uv":"[u,v]","size":"[w,h]","ray":"{origin,dir}","elevation":"number (degrees)","clouds_above":"number","has_clouds":"boolean","sun":"[yaw,pitch]|null","block?":"string","index?":"integer","nav?":"string","point?":"[x,y,z]","live?":"object","selected":"boolean","picked":"sky|clouds|sun|null"}"#,
        r#"{"uv":[0.5,0.1]}"#,
    ),
    def(
        m::VIEW_STATS,
        "What the viewport draws for the open map: lightmap pages and each BSP's lighting, the world's triangles by blend, every material (template, blend, picture), the sky (or why none draws), its sun and fog, gameplay annotation counts from the last evaluated frame, and the Render view's picture of the game: its source (surface: the game's shared GPU surfaces, no copy; ring: one CPU copy a frame), frames per second and why it fell back to the ring; and the World's view, its source, why no new game frame comes and how the own game last exited; and the picture's size against the pane's",
        "{}",
        r#"{"scene":"boolean","lightmap_pages":"integer","bsps":"[{bsp,lighting,detail}]","triangles":"{blend: integer}","solid_triangles":"integer","lightmapped_triangles":"integer","materials":"[{shader,template,blend,blend_from_passes,emissive,base,details,mask}]","sky":"string|null","sky_gap":"string|null (why no sky draws: each sky and the step it failed at)","atmosphere":"{sky,sun,fog,fallback_rgb}","gameplay_overlay":"{size,view_projection,tiers,visible,clusters,classes,draws,fill_vertices,wires,glyph_vertices,uploads,uploaded_bytes,allocations}|null","render_view":"{source:surface|ring|null,state,fps,frames,dropped,size,fell_back}|null","world":"{view:render|edit,source:game|draft,why,exited:{code,signal,why,log,restarts}|null,restarts}","picture":"{pane:[w,h],frame:[w,h],shown:[w,h],pane_aspect,frame_aspect,letterboxed}|null (pixels: the World pane, the frame drawn in it and the rectangle it is shown in; null until a frame is drawn)"}"#,
        "null",
    ),
    // Planned namespaces: designed seams with no provider yet. `model.list`,
    // `read`, `render` and `check` are the models provider's (api/models.rs).
    planned(
        m::EFFECT_FIRE,
        "Play an effect in the running game. The game has no call for it yet: docs/tools/effect-edit/effect-documents.md, \"What the game needs\"",
        r#"{"tag":"string","loop?":"boolean","at?":"[x,y,z]"}"#,
        "the game's effect.play",
    ),
    planned(
        m::MODEL_COLORS,
        "A player's primary, secondary, detail and emblem colours",
        r#"{"player?":"integer","colors?":"any"}"#,
        "player models (not started)",
    ),
    planned(
        m::MODEL_EMBLEM,
        "A player's emblem: foreground, background, colours",
        r#"{"player?":"integer","emblem?":"any"}"#,
        "player models (not started)",
    ),
    planned(
        m::CUSTOM_LIST,
        "Customisation choices: armour permutations per region and what unlocks them",
        r#"{"biped?":"string"}"#,
        "customisation (later)",
    ),
    planned(
        m::CUSTOM_SET,
        "Pick an armour permutation for a region",
        r#"{"biped":"string","region":"string","permutation":"string"}"#,
        "customisation (later)",
    ),
    def(
        m::CHECK_SWEEP,
        "Start a sweep: one content check over many items as a job (check.sweep.kinds lists the kinds). held-weapons draws the biped `subject` holding each weapon (`over`: weap by default, another group or a list of tags) through model.render's third_person view, `views` hold (its idle for the weapon's class and type, the default) and rest. tier: draft (ick's renderer). Pictures and a contact sheet go to `out` (default the cache directory's studio/sweep/; never into a Git checkout). `workers` items are drawn each turn of ick's loop; check.sweep.result waits and reads it",
        r#"{"kind":"string","subject":"string","over?":"string (an object group) | [string] (tags)","tier":"draft","views?":"[string]","out?":"string (a directory)","workers?":"integer (1..16, default 1)","size?":"[w,h] (default [320,240])","map?":"string (a map of the source; default the scenario tool's)","pogo?":"boolean"}"#,
        r#"{"id":"integer","total":"integer","dir":"string"}"#,
        r#"{"kind":"held-weapons","subject":"chief","tier":"draft","map":"court","out":"$OUT/sweep"}"#,
    ),
    def(
        m::CHECK_SWEEP_RESULT,
        "A sweep's rows so far: each item with its pictures or its named failure and why, and the contact sheet once done. wait_ms runs the sweep in this call until it is done or the time is up (at most 600000)",
        r#"{"id":"integer","wait_ms?":"integer"}"#,
        r#"{"id":"integer","kind":"string","subject":"string","done":"boolean","total":"integer","drawn":"integer","ok":"integer","failed":"integer","views":"[string]","dir":"string","rows":"[{item,tag,ok,images:[{view,path}],notes,failure?,why?}]","sheet":"string|null","sheet_error?":"string","took_ms":"integer"}"#,
        r#"{"id":1,"wait_ms":60000}"#,
    ),
    def(
        m::CHECK_SWEEP_KINDS,
        "The sweep kinds: each one's subject, what it goes over by default, its views and the failure names its rows carry",
        "{}",
        r#"{"tiers":"[string]","runner_failures":"[string]","kinds":"[{kind,summary,subject,over,views,default_views,failures}]"}"#,
        "{}",
    ),
    planned(
        m::WORKSPACE_IMPORT,
        "Store a map as an import layer, so only what differs from the tree is held",
        r#"{"map?":"string (a .map file)","path?":"string (a folder of them)","name":"string"}"#,
        "imports as layers (W9)",
    ),
    def(
        m::TOOLS_LIST,
        "The few tools an AI uses Studio with over all of these methods, as `h2studio mcp` lists them to a client: each one's name, what it is for and the JSON Schema of its arguments, with the instructions that go before them",
        "{}",
        r#"{"instructions":"string","tools":"[{name,title,description,input_schema,reads_only}]"}"#,
        "null",
    ),
    def(
        m::TOOLS_CALL,
        "Run one of the tools of tools.list. It is an assistant's call whoever makes it: what is the owner's (verdicts, publishing, what may cost money, saving over a file, deleting) is refused and says which button is theirs. `text` is what the AI reads; what was read from a level, a package or a file is in it between <studio-data> and </studio-data>, and in `data`. A tool that could not do it answers `failed` with why. `refused` is for whoever shows it: `why` is verdict, publishing, paid, saving_over, deleting, window or edit. `conversation` is the one of Studio's own assistant, and its edits are put down to it. In the window a picture of it is answered once the next frame is drawn",
        r#"{"name":"context|find|read|change|picture|check|simulate|history|help|call","arguments?":"object (as the tool's input_schema)","conversation?":"string","set?":"object (history, do offer: copy.set's set)"}"#,
        r#"{"text":"string","data":"any","next?":"[string]","picture?":"{path,width,height}","refused?":"{why,words,owner?:{method,params,words,where}}","failed?":"boolean"}"#,
        r#"{"name":"context"}"#,
    ),
    def(
        m::COPY_SETTING,
        "Whether assistants work in the open level (live) or in a copy of it whose edits come back as one change set for the owner to accept (copy). `works_in` changes it, which is the owner's to do: Tools > Settings has the same switch",
        r#"{"works_in?":"live|copy"}"#,
        r#"{"works_in":"live|copy"}"#,
        "{}",
    ),
    def(
        m::COPY_START,
        "Write a copy of the open level for an assistant to work in: the level as it is now, unsaved edits and all, the package saves go to and its drafted texts, in a folder of its own. Nothing here changes or counts as saved. Answers `works_in` live with why when there is no copy to make: the setting is live, no level is open, or the owner asked for an edit where they see it. h2studio mcp calls this and opens the copy in a Studio with no window",
        "{}",
        r#"{"works_in":"live|copy","why?":"string","id?":"string","dir?":"string","data?":"string (its --data)","shared?":"string|null (its --disc)","level?":"string"}"#,
        "{}",
    ),
    def(
        m::COPY_OPEN,
        "Open the copy copy.start wrote in `dir`. REFUSED in a Studio with a window or with unsaved edits. What the tool `change` does from then on is the copy's change set",
        r#"{"dir":"string"}"#,
        r#"{"id":"string","level":"string"}"#,
        r#"{"dir":"$OUT/copy"}"#,
    ),
    def(
        m::COPY_SET,
        "The change set of the copy this Studio holds: every edit `change` made and Undo has not taken back, each with what it was made over. `left_out` counts the steps made another way, which a set does not hold. REFUSED in a Studio that holds no copy",
        "{}",
        r#"{"edits":"integer","left_out":"integer","set":"object (tools.call's set)"}"#,
        "{}",
    ),
    def(
        m::COPY_READ,
        "A change set that was offered (the history tool, do offer) and how each edit of it stands against the open level: fits, same (the level says that already), clash (the owner has changed that field since, to `owners`), moved (the list it is in has changed) or refused, both with why. Accept makes the ones that fit and the clashes the owner took",
        r#"{"id":"string"}"#,
        r#"{"id":"string","title":"string","level":"string","package":"string","review":"integer|null","state":"pending|accepted|changes_asked|discarded","comment":"string|null","edits":"integer","left_out":"integer","summary?":"string","rows?":"[{row,id,path,was,now,stands,do?,owners?,why?,take?}]","not_compared?":"string"}"#,
        r#"{"id":"example"}"#,
    ),
    def(
        m::COPY_TAKE,
        "The owner's choice on edit `row` of a change set they have changed the same field of: `take` true puts the change over theirs at Accept, false keeps theirs. An assistant is refused it",
        r#"{"id":"string","row":"integer","take":"boolean"}"#,
        r#"{"id":"string","summary?":"string","rows?":"[as copy.read]","state":"string"}"#,
        r#"{"id":"example","row":0,"take":true}"#,
    ),
    def(
        m::NOTES_READ,
        "The notes assistants and the owner keep on a package: names, its style, what was turned down. They are kept on this machine, and no package holds one. `package` is the one edits go to when it is left out",
        r#"{"package?":"string"}"#,
        r#"{"package":"string","notes":"[{id,by:owner|assistant,text}]","most":"integer"}"#,
        "{}",
    ),
    def(
        m::NOTES_WRITE,
        "Add a note on a package (`text`), or change (`note` and `text`) or remove (`note` alone) one an assistant wrote. Whoever calls this writes as an assistant: the owner's own notes are written on the package's page, and changing one is REFUSED. A note is one line of up to 240 letters, and a package has up to 40",
        r#"{"package?":"string","note?":"integer","text?":"string"}"#,
        r#"{"package":"string","done":"{id,was,now}","notes":"[as notes.read]"}"#,
        r#"{"text":"The red base is called Alpha"}"#,
    ),
];

/// The parsed shape: field name, required.
fn shape_keys(shape: &str) -> Vec<(String, bool)> {
    match serde_json::from_str::<Value>(shape) {
        Ok(Value::Object(o)) => o
            .keys()
            .map(|k| match k.strip_suffix('?') {
                Some(k) => (k.to_owned(), false),
                None => (k.clone(), true),
            })
            .collect(),
        _ => Vec::new(),
    }
}

/// An error with a code from [`studio_proto::code`].
pub fn err(code: i64, message: impl Into<String>) -> RpcError {
    RpcError::new(code, message)
}

/// A call's outcome.
pub type Reply = Result<Value, RpcError>;

/// Keep the first position of a name and the last definition of it.
/// The vector is the public listing order. Calls only need the index.
#[derive(Clone, Default)]
struct MethodTable {
    ordered: Vec<MethodDef>,
    index: std::collections::HashMap<&'static str, usize>,
}

impl MethodTable {
    fn extend(&mut self, definitions: impl IntoIterator<Item = MethodDef>) {
        use std::collections::hash_map::Entry;
        for d in definitions {
            // Here, so that the list, the assistant's tools and the command pane
            // all have it.
            let d = d.said(host_shell::words::fixed);
            match self.index.entry(d.name) {
                Entry::Occupied(slot) => self.ordered[*slot.get()] = d,
                Entry::Vacant(slot) => {
                    slot.insert(self.ordered.len());
                    self.ordered.push(d);
                }
            }
        }
    }

    fn get(&self, name: &str) -> Option<&MethodDef> {
        self.index.get(name).map(|&i| &self.ordered[i])
    }
}

/// The most time one turn of the serve loop is for what plays: a call that
/// takes long skips nothing.
const LONGEST_TURN: std::time::Duration = std::time::Duration::from_millis(100);

/// The API's state over an [`App`]: its providers and a GPU for renders.
pub struct Api {
    commands: command::CommandBar,
    /// Fixture provider registration is the marker for a private serve process.
    tour_pose: Option<std::rc::Rc<std::cell::Cell<tour_state::Pose>>>,
    /// When the serve loop last ran what pages do between frames.
    worked: Option<std::time::Instant>,
    /// Answer ahead of the built-in methods (the seams' lanes).
    providers: Vec<Box<dyn Provider>>,
    /// Only the providers installed by `new` have fixed definitions.
    builtin_count: usize,
    /// The offscreen renderer, made on the first render. The serve loop's
    /// captures draw on it too: each is a window of its own over the one
    /// App, and what the App keeps for its pictures goes from one to the next.
    gpu: Option<Result<view::Gpu, String>>,
    /// Whether a window shows the edits (`session.status`).
    pub window: bool,
    /// The socket's `review.wait` calls with no verdict yet, answered
    /// between frames ([`Self::settle_waits`]).
    waits: Vec<review::Parked>,
    /// The socket's `game.wait_frame` calls with no frame yet, answered
    /// between frames ([`Self::settle_waits`]).
    frame_waits: Vec<game_wait::Parked>,
    /// The parked `mix.save` calls and their sounds: each is answered once
    /// the game's tags are read and the sound is saved.
    saves: Vec<(server::Incoming, u64)>,
    /// The assistant's questions the owner has yet to answer.
    asks: Vec<assistant::Held>,
    /// `shell.capture` calls the window has yet to draw: the connection and
    /// the file it will write ([`shell_capture::window_answer`]).
    captures: Vec<(server::Incoming, String)>,
    /// The serve loop's game link, lent to `shell.capture` for one turn so
    /// the capture draws the real link and starts no game of its own.
    lent: Option<crate::play::Play>,
    /// The changes the tools made that Undo still has ([`tools`]).
    made: tools::Made,
    /// The copy of the owner's level this Studio holds for an assistant.
    copy: Option<tools::copy::Copy>,
    /// What the tools were asked and what they answered.
    pub(crate) tally: tools::Tally,
    /// This window's agent session grants and journal, shared with its
    /// agent listener ([`scope`]).
    grants: std::sync::Arc<scope::Grants>,
    /// `check.sweep`'s jobs, advanced between frames
    /// ([`Self::step_sweeps`]).
    sweeps: sweep::Sweeps,
    /// Requests held while a level loads on its worker
    /// (`app::loading`), answered in order once it is in. `true` marks
    /// the call that started the open: it runs again then, and answers
    /// what it would have answered had the open been inline.
    held: std::collections::VecDeque<(server::Incoming, bool)>,
    /// The socket's calls that wait for the Index or a clean-up, answered
    /// between frames ([`Self::settle_later`]).
    later: Vec<later::Later>,
}

impl Default for Api {
    fn default() -> Self {
        Self::new()
    }
}

impl Api {
    /// The API with every lane's provider registered ([`seams::register`]).
    pub fn new() -> Self {
        let mut api = Api {
            commands: Default::default(),
            tour_pose: None,
            worked: None,
            providers: Vec::new(),
            builtin_count: 0,
            gpu: None,
            window: false,
            waits: Vec::new(),
            frame_waits: Vec::new(),
            later: Vec::new(),
            saves: Vec::new(),
            asks: Vec::new(),
            captures: Vec::new(),
            held: Default::default(),
            lent: None,
            made: Default::default(),
            copy: None,
            tally: Default::default(),
            grants: std::sync::Arc::new(scope::Grants::new()),
            sweeps: Default::default(),
        };
        seams::register(&mut api);
        api.register(Box::new(physics_lab::PhysicsLabApi));
        api.register(Box::new(profiler::ProfilerApi));
        api.register(Box::new(vr_desk::VrApi));
        api.builtin_count = api.providers.len();
        api
    }

    /// API for a private, isolated serve process, with no external devices.
    pub fn isolated() -> Self {
        let mut api = Self::new();
        let pose = std::rc::Rc::new(std::cell::Cell::new(tour_state::Pose::default()));
        api.register(Box::new(tour_state::StandIns::new(pose.clone())));
        api.tour_pose = Some(pose);
        api
    }

    fn isolated_serve(&self) -> bool {
        !self.window && self.tour_pose.is_some()
    }

    /// Adds a provider: it answers its methods ahead of the built-in ones
    /// (and of the planned stubs), and `session.methods` lists its
    /// definitions in place of theirs.
    pub fn register(&mut self, p: Box<dyn Provider>) {
        self.providers.push(p);
    }

    /// Every method: the table, with providers' definitions over it.
    pub fn methods(&self) -> Vec<MethodDef> {
        self.method_table().ordered.clone()
    }

    fn method_table(&self) -> std::borrow::Cow<'static, MethodTable> {
        // Share only the immutable shapes. Each Api owns its handlers,
        // and a later registration can change its answers between calls.
        static BUILTINS: std::sync::OnceLock<MethodTable> = std::sync::OnceLock::new();
        let (builtins, extra) = self.providers.split_at(self.builtin_count);
        let mut table = std::borrow::Cow::Borrowed(BUILTINS.get_or_init(|| {
            let mut table = MethodTable::default();
            table.extend(METHODS.iter().cloned());
            for provider in builtins {
                table.extend(provider.methods());
            }
            table
        }));
        for provider in extra {
            table.to_mut().extend(provider.methods());
        }
        if self.isolated_serve() {
            table.to_mut().extend([
                tour_state::example::METHOD,
                tour_state::geometry::METHOD,
                tour_state::console::METHOD,
                tour_state::playlists::METHOD,
                tour_state::play_checks::METHOD,
                problems::TOUR_START,
                sandbox_design::TOUR_HUD_COMPARE,
                shell_press::METHOD,
            ]);
        }
        table
    }

    /// Answers one request; `None` for a notification (no id).
    pub fn handle(&mut self, app: &mut App, req: Request) -> Option<Response> {
        let id = req.id.clone();
        let was = std::mem::replace(&mut self.commands.program, true);
        let r = self.call(app, &req.method, req.params);
        self.commands.program = was;
        let id = id?;
        Some(match r {
            Ok(v) => Response::ok(id, v),
            Err(e) => Response::err(id, e),
        })
    }

    /// Runs one call: checks its params against the method's shape, then
    /// asks the providers, then the built-in methods.
    ///
    /// What it reads from the disc it reads inline, for its answer needs
    /// it; `tag.browse` from the socket is held while a worker reads
    /// (docs/apps/studio/loading.md, "The agent API").
    pub fn call(&mut self, app: &mut App, method: &str, params: Value) -> Reply {
        // A test that listens keeps what the hand asked for (docs/apps/studio/ui-hits.md).
        #[cfg(all(test, feature = "native"))]
        if heard::takes_call(method, &params) {
            return Err(err(code::REFUSED, "a test keeps this call"));
        }
        // A drop or a command can add a reference just as the picture API
        // can. None of these calls constitutes a person's pick in the window.
        let previous = std::mem::replace(&mut app.maker.from_api, true);
        let asked = app.pending().is_some();
        let reply = app.reads_for_call(method == m::TAG_BROWSE, |app| self.call_now(app, method, params));
        app.maker.from_api = previous;
        if asked || leaving::may_ask(method) {
            return reply;
        }
        leaving::answered(app, reply)
    }

    fn call_now(&mut self, app: &mut App, method: &str, params: Value) -> Reply {
        let _scope = mem_watch::scope("agent.request");
        if self.window && method == tour_state::METHOD {
            return Err(err(code::REFUSED, "Tour stand-ins require isolated headless Studio"));
        }
        if method == shell_press::METHOD.name && !self.isolated_serve() {
            return Err(err(code::REFUSED, shell_press::PRIVATE_ONLY));
        }
        let methods = self.method_table();
        let Some(d) = methods.get(method) else {
            return Err(err(
                code::METHOD_NOT_FOUND,
                format!("no method {method} (session.methods lists them)"),
            ));
        };
        let mut params = match params {
            Value::Null => Value::Object(Default::default()),
            Value::Object(o) => Value::Object(o),
            other => {
                return Err(err(
                    code::INVALID_PARAMS,
                    format!("{method}: params are an object, not {other}"),
                ));
            }
        };
        // A planned method (no provider has defined it) is not built
        // whatever its params: say so first.
        if let Some(lane) = d.planned {
            let mut e = err(
                code::NOT_YET,
                format!("{method} is planned, not built yet: {lane} builds it"),
            );
            e.data = Some(json!({ "lane": lane, "method": method }));
            return Err(e);
        }
        // An assistant's call that is the owner's to make, however it got
        // here (`command.run` included). Before its params are looked at:
        // mending those would not make it the assistant's.
        if self.commands.chat
            && let Some(e) = tools::gate::owner_refusal(app, method, &params)
        {
            return Err(e);
        }
        if self.commands.chat && method == m::SHELL_CAPTURE {
            tools::check_window(app)?;
        }
        check_params(d, &params)?;
        if method == tour_state::example::METHOD.name {
            return tour_state::example::call(self, app, params);
        }
        if method == tour_state::geometry::METHOD.name {
            return tour_state::geometry::open(self, app, params);
        }
        if method == tour_state::console::METHOD.name && self.isolated_serve() {
            return tour_state::console::set(app, &P(&params));
        }
        if method == tour_state::play_checks::METHOD.name && self.isolated_serve() {
            return tour_state::play_checks::set(app, &P(&params));
        }
        if method == tour_state::playlists::METHOD.name && self.isolated_serve() {
            return tour_state::playlists::set(self, app, &P(&params));
        }
        if method == problems::TOUR_START.name && self.isolated_serve() {
            return problems::tour_start(self, app, &P(&params));
        }
        if method == sandbox_design::TOUR_HUD_COMPARE.name && self.isolated_serve() {
            return sandbox_design::tour_hud_compare(app, &P(&params));
        }
        if method == shell_press::METHOD.name && self.isolated_serve() {
            app.packages_changed();
            let pose = self.tour_pose.as_ref().map(|pose| pose.get()).unwrap_or_default();
            return tour_state::capture(pose, app, |app| {
                shell_press::call(app, self.lent.as_mut(), &mut self.gpu, &P(&params))
            });
        }
        // In Forge mode a call that edits the scenario is refused as the
        // window's action is (`app::forge_mode`).
        if app.forge_mode_on()
            && let Some(why) = crate::app::forge_mode::method_refusal(method)
        {
            return Err(err(code::REFUSED, format!("Forge mode: {why}")));
        }
        // A tool's own Draft (`bench.stage {tool}`) is another provider's
        // picture: drawn here, then handed to the stage as `_made`. Diff
        // compares it unless the call names a `draft` of its own.
        if method == m::BENCH_STAGE
            && let Some(tool) = params.get("tool").and_then(Value::as_str).map(str::to_owned)
        {
            bench_draft::check_tool(&tool)?;
            let view = params.get("view").and_then(Value::as_str).unwrap_or("");
            let wants = view == "draft" || (view == "diff" && params.get("draft").is_none());
            if wants {
                let made = bench_draft::make(self, app, &tool, &P(&params))?;
                if view == "diff" {
                    params["draft"] = made["path"].clone();
                }
                params["_made"] = made;
            }
        }
        if agent_proto::memory_serve::supports(method) {
            return agent_proto::memory_serve::call(method, params);
        }
        // Reads and command lookup do not write packages. A command's
        // actual action or nested method invalidates them if needed.
        if !matches!(method, m::STUDIO_PERF | m::STUDIO_THREADS | m::RULES_VIEW
            | m::VIEW_CAMERA | m::VIEW_STATS | m::GAME_STATUS | m::SHELL_THEME
            | m::COMMAND_LIST | m::COMMAND_RUN | m::SHELL_COMMAND)
            && !method.starts_with("session.")
            && !profiler::reads(method)
            && !vr_desk::reads(method)
        {
            app.packages_changed();
        }
        for p in &mut self.providers {
            if let Some(r) = p.call(app, method, &params) {
                return r;
            }
        }
        let p = P(&params);
        match method.split('.').next().unwrap_or("") {
            "session" => self.session(app, method, &p),
            "get_started" => get_started(app, method, &p),
            "tools" => tools::call(self, app, method, &p),
            "copy" => tools::copy::call(self, app, method, &p),
            "notes" => tools::notes::call(app, method, &p),
            "guide" => guide::call(app, method, &p),
            "rules" if method == m::RULES_VIEW => Ok(app.rules_view.report(self.window)),
            "source" | "doc" => docs::call(app, method, &p),
            "command" => self.command(app, method, &p, &methods.ordered),
            "shell" if method == m::SHELL_MENU => self.shell_menu(app, &p),
            "shell" if method == m::SHELL_MENUS => crate::app::commands::menu_bar::list(app, &p),
            "shell" if method == m::SHELL_COMMAND => self.shell_command(app, &p),
            "shell" if method == m::SHELL_DIALOGS => shell::dialogs(app),
            "shell" if method == m::SHELL_DIALOG => shell::dialog(app, self.window, &p),
            "shell" if method == m::SHELL_THEME => shell_capture::theme(&p),
            "shell" if method == m::SHELL_CAPTURE => {
                let isolated = self.isolated_serve();
                let pose = self.tour_pose.as_ref().map(|pose| pose.get()).filter(|_| isolated);
                let mut draw = |app: &mut App| {
                    shell_capture::call(app, self.window, isolated, self.lent.as_mut(), &mut self.gpu, &p)
                };
                if let Some(pose) = pose {
                    tour_state::capture(pose, app, draw)
                } else {
                    draw(app)
                }
            },
            "shell" => shell::call(app, method, &p),
            "asset" if method == asset_compile::NAME => asset_compile::call(app, &p),
            "asset" | "assets" => assets::call(app, method, &p),
            "package" => packages::call(app, method, &p),
            "change" => changes::call(app, method, &p),
            "problems" => problems::call(app, method, &p),
            "tag" if matches!(method, m::TAG_NEW_FROM | m::TAG_TAKE) => patches::bring(app, method, &p),
            "tag" => tags::call(app, method, &p),
            "scenario" => scenario::call(app, method, &p),
            "volume" => scenario::volume(app, method, &p),
            "names" => names::call(app, method, &p),
            "collision" => collision::call(app, method, &p),
            "playlist" => playlists::call(app, method, &p),
            "ui" if matches!(method, m::UI_CONSISTENCY | m::UI_COMPONENTS) => {
                ui_kit::call(app, method, &p)
            }
            "ui" => ui_screens::call(app, method, &p),
            "workspace" => workspace::call(app, method, &p),
            "node" => nodes::call(app, method, &p),
            "chain" => chain::call(app, method, &p),
            "layout" => layout::call(app, method, &p),
            "patches" => patches::call(app, method, &p),
            "view" => self.view(app, method, &p),
            "card" => self.card(app, method, &p),
            "clouds" if method == m::CLOUDS_RENDER => self.clouds_render(app, &p),
            "check" if method.starts_with("check.sweep") => sweep::call(self, app, method, &p),
            _ => Err(err(code::METHOD_NOT_FOUND, format!("no method {method}"))),
        }
    }

    /// `shell.menu`: a window item is queued for the window; the Live
    /// account answers its status; any other bar item runs as the command
    /// bar runs it.
    fn shell_menu(&mut self, app: &mut App, p: &P) -> Reply {
        use crate::app::commands::{BarTarget, menu_bar};
        let asked = p.str("item")?;
        if let Some(menu) = crate::app::play_way::Menu::of_id(asked) {
            return menu_bar::play(app, self.window, menu, p);
        }
        let id = menu_bar::resolve(asked).ok_or_else(|| menu_bar::unknown(asked))?;
        if id == menu_bar::ACCOUNT {
            return Ok(json!({"result": self.call(app, m::LIVE_STATUS, Value::Null)?}));
        }
        if id == menu_bar::CODEX {
            return Ok(json!({"result": self.call(app, "codex.status", json!({}))?}));
        }
        if let Some(method) = menu_bar::account_method(&id) {
            return Ok(json!({"result": self.call(app, method, Value::Null)?}));
        }
        if menu_bar::is_window_item(&id) {
            return menu_bar::request(app, self.window, p);
        }
        match menu_bar::bar_target(app, &id) {
            None | Some(BarTarget::Registered(_)) => Err(err(code::REFUSED, format!("{id} is unavailable"))),
            Some(BarTarget::Method { name, params }) => Ok(json!({"result": self.call(app, name, params)?})),
            Some(BarTarget::Action(action)) => {
                self.persons_switch(&action)?;
                Ok(json!({"result": {"log": app.perform(action, false).map_err(scenario::refused)?}}))
            }
            Some(BarTarget::Disabled) => {
                let why = menu_bar::off_reason(app, &id).unwrap_or_else(|| format!("{id} is unavailable"));
                Err(err(code::REFUSED, why))
            }
        }
    }

    fn session(&mut self, app: &mut App, method: &str, p: &P) -> Reply {
        match method {
            m::STATUS => Ok(json!({
                "protocol": studio_proto::PROTOCOL,
                "window": self.window,
                "tool": tool_name(app.tool),
                "source": app.source().map(|s| s.path().display().to_string()),
                "docs": docs::list(app),
                "safe_start": app.frame.safe_start.as_ref().map(|offer| offer.json()),
            })),
            m::SESSION_SAFE_START => safe_start(app, p),
            m::METHODS => methods_list(&self.method_table().ordered, p),
            // A grant is checked on the agent listener (`scope::gate`).
            // Here it binds nothing: a client that meant to bind has the
            // wrong socket, and must not run its call with the owner's
            // authority.
            m::SESSION_BIND => Err(err(
                code::REFUSED,
                "session.bind is for the agent socket; this socket is the owner's and takes no grant",
            )),
            m::LOG => {
                let n = p.opt_u64("last")?.unwrap_or(20) as usize;
                let log = app.log();
                Ok(Value::Array(
                    log[log.len().saturating_sub(n)..]
                        .iter()
                        .map(|l| {
                            json!({
                                "at": l.at,
                                "error": l.status.is_error(),
                                "text": l.status.text(),
                            })
                        })
                        .collect(),
                ))
            }
            _ => Err(err(code::METHOD_NOT_FOUND, format!("no method {method}"))),
        }
    }

    /// `clouds.render` (api/world.rs): a picture of the clouds, on the
    /// API's GPU.
    fn clouds_render(&mut self, app: &mut App, p: &P) -> Reply {
        let gpu = self.gpu.get_or_insert_with(|| view::Gpu::new().map_err(|e| format!("{e:#}")));
        match gpu {
            Ok(gpu) => world::clouds_render(gpu, app, p),
            Err(e) => Err(err(
                code::NO_GPU,
                format!("no renderer here ({e}): the clouds are drawn on the GPU and nothing else stands in for them"),
            )),
        }
    }

    fn card(&mut self, app: &mut App, method: &str, p: &P) -> Reply {
        match method {
            m::CARD_LIST => card::list(app, p),
            m::CARD_RENDER => {
                let gpu = self
                    .gpu
                    .get_or_insert_with(|| view::Gpu::new().map_err(|e| format!("{e:#}")));
                match gpu {
                    Ok(gpu) => card::render(gpu, app, p),
                    Err(e) => Err(err(
                        code::NO_GPU,
                        format!("no renderer here ({e}): a card is rendered on the GPU and nothing else stands in for it"),
                    )),
                }
            }
            _ => Err(err(code::METHOD_NOT_FOUND, format!("no method {method}"))),
        }
    }

    fn view(&mut self, app: &mut App, method: &str, p: &P) -> Reply {
        match method {
            m::VIEW_CAMERA => view::camera(app, p),
            m::VIEW_LAYERS => view::layers(app, p),
            m::VIEW_STATS => view::stats(app, p),
            m::VIEW_LIGHTING => view::lighting(app, p),
            m::VIEW_OBJECT_LIGHT => view::object_light(app, p),
            m::VIEW_OBJECT_TIME => view::object_time(app, p),
            m::VIEW_PICK => view::pick(app, p),
            m::VIEW_SNAPSHOT => {
                let gpu = self
                    .gpu
                    .get_or_insert_with(|| view::Gpu::new().map_err(|e| format!("{e:#}")));
                match gpu {
                    Ok(gpu) => view::snapshot(gpu, app, p),
                    Err(e) => Err(err(code::NO_GPU, format!("no renderer here: {e}"))),
                }
            }
            _ => Err(err(code::METHOD_NOT_FOUND, format!("no method {method}"))),
        }
    }

    /// One turn of `h2studio --serve`: waits up to `wait` for a request,
    /// answers every one queued, then runs the game link as the window does
    /// between frames, so `game.*` and `mirror.*` work with no window.
    /// A short film and a video that is read for motion capture go on too.
    /// False once the socket's queue has closed.
    pub fn serve_once(
        &mut self,
        app: &mut App,
        play: &mut crate::play::Play,
        rx: &std::sync::mpsc::Receiver<server::Incoming>,
        wait: std::time::Duration,
    ) -> bool {
        use std::sync::mpsc::RecvTimeoutError;
        app.poll_loads();
        match rx.recv_timeout(wait) {
            Ok(inc) => {
                self.lend(play);
                if self.held.is_empty() {
                    self.take(app, inc);
                } else {
                    self.held.push_back((inc, false));
                }
                self.pump(app, rx);
                self.give_back(play);
            }
            Err(RecvTimeoutError::Timeout) if self.held.is_empty() && self.later.is_empty() => self.settle_waits(app),
            // What a held call waits for may be in.
            Err(RecvTimeoutError::Timeout) => {
                self.lend(play);
                self.pump(app, rx);
                self.give_back(play);
            }
            Err(RecvTimeoutError::Disconnected) => return false,
        }
        app.pairing.level_view.unwatched = true;
        play.update(app);
        app.poll_simulation();
        app.poll_bot_nav();
        app.poll_light_probe();
        app.poll_ground();
        // The workspace's background extraction, as the window polls it
        // each frame.
        app.poll_workspace();
        app.tick_getting_ready();
        app.poll_game_says();
        app.poll_jobs();
        app.poll_check();
        app.training_tick();
        let now = std::time::Instant::now();
        let since = self.worked.replace(now).map_or(std::time::Duration::ZERO, |was| now - was);
        app.pages_tick(since.min(LONGEST_TURN).as_secs_f32(), None);
        // Outside editors' saves, as the window polls them each frame.
        app.poll_external(std::time::Instant::now());
        true
    }

    /// The device the video of the open film is drawn with where there is no
    /// window: the one captures are drawn with.
    fn film_device(&mut self, app: &App) -> Option<&gfx::GfxContext> {
        app.film.desk.as_ref()?;
        let gpu = self.gpu.get_or_insert_with(|| view::Gpu::new().map_err(|e| format!("{e:#}")));
        gpu.as_ref().ok().map(|gpu| &gpu.ctx)
    }

    /// Lends the serve loop's game link to the calls of one turn
    /// (`shell.capture` draws with it).
    pub(crate) fn lend(&mut self, play: &mut crate::play::Play) {
        self.lent = Some(std::mem::take(play));
    }

    /// Takes the game link back after [`Self::lend`].
    pub(crate) fn give_back(&mut self, play: &mut crate::play::Play) {
        if let Some(p) = self.lent.take() {
            *play = p;
        }
    }

    /// Runs the window's preview action through the document form of
    /// `game.preview` and keeps its result visible in the Game panel.
    pub fn run_preview_asks(&mut self, app: &mut App) {
        if let Some(doc) = app.preview.ask.take() {
            let id = app.doc_id(doc);
            if let Err(e) = self.call(app, m::GAME_PREVIEW, json!({"doc": id})) {
                app.error(e.message);
            }
        }
        if let Some(id) = app.reference.capture_ask.take() {
            let mut params = json!({"id": id});
            if let Some(dir) = &app.reference.dir {
                params["dir"] = json!(dir.display().to_string());
            }
            app.reference.captured = Some(match self.call(app, m::REFERENCE_CAPTURE, params) {
                Ok(done) => {
                    let n = done["captures"].as_array().map_or(0, |c| c.iter().filter(|x| x["png"].is_string()).count());
                    format!("Captured {n} on this disc")
                }
                Err(e) => e.message,
            });
            app.reference.invalidate();
        }
        if let Some(id) = app.preview.last_job
            && app.preview.report.as_ref().is_some_and(|r| matches!(r["state"].as_str(), Some("sending" | "running")))
        {
            match self.call(app, m::GAME_RESULT, json!({"id": id})) {
                Ok(report) => app.preview.report = Some(report),
                Err(e) => app.preview.report = Some(json!({"state": "failed", "why": e.message})),
            }
        }
    }

    /// Answers every request waiting on `rx`; returns how many.
    pub fn pump(
        &mut self,
        app: &mut App,
        rx: &std::sync::mpsc::Receiver<server::Incoming>,
    ) -> usize {
        self.run_preview_asks(app);
        app.poll_loads();
        let mut n = 0;
        loop {
            // While a level loads, calls wait their turn: each one after
            // the call that started it sees the level in
            // (docs/apps/studio/loading.md, "The agent API").
            let read = app.reads.busy() && self.held.front().is_some_and(|(_, replay)| *replay);
            if app.loads.busy() || read {
                while let Ok(inc) = rx.try_recv() {
                    self.held.push_back((inc, false));
                }
                break;
            }
            let (inc, replay) = match self.held.pop_front() {
                Some(held) => held,
                None => match rx.try_recv() {
                    Ok(inc) => (inc, false),
                    Err(_) => break,
                },
            };
            if replay {
                app.replay_loads(|app| self.take(app, inc));
            } else {
                self.take(app, inc);
            }
            n += 1;
        }
        n += self.settle_later(app);
        self.settle_waits(app);
        n
    }

    /// Runs again the calls whose wait is over, and answers them; how many.
    fn settle_later(&mut self, app: &mut App) -> usize {
        if self.later.is_empty() || app.loads.busy() {
            return 0;
        }
        app.poll_workspace();
        let mut n = 0;
        for call in std::mem::take(&mut self.later) {
            match call.settle(app) {
                Err(waits) => self.later.push(waits),
                Ok(Some(inc)) => {
                    self.take(app, inc);
                    n += 1;
                }
                Ok(None) => {}
            }
        }
        n
    }

    /// How many calls wait for the Index or a clean-up.
    pub fn put_by(&self) -> usize {
        self.later.len()
    }

    /// How many calls wait on a level loading or a map's tags being read.
    pub fn held(&self) -> usize {
        self.held.len()
    }

    /// Whether the call just run started a level loading on its worker, or
    /// waits on a map's tags there, since `(opens, asked)`: it is held, to
    /// run again once they are in.
    fn hold_for_load(&mut self, app: &App, (opens, asked): (u64, u64), inc: server::Incoming) -> Option<server::Incoming> {
        let level = app.loads.generation() != opens && app.loads.busy();
        let read = app.reads.asked() != asked && app.reads.busy();
        if level || read {
            self.held.push_front((inc, true));
            return None;
        }
        Some(inc)
    }

    /// Answers one request from the socket. A `review.wait` with no
    /// verdict yet, or a `game.wait_frame` with no frame yet, is not
    /// answered here: it is parked, so the window stays live
    /// ([`Self::settle_waits`]).
    fn take(&mut self, app: &mut App, inc: server::Incoming) {
        // The serve loop has no window to lend a film its device.
        if self.lent.is_some() && app.film.gpu.is_none() {
            app.film.gpu = self.film_device(app).cloned();
        }
        app.reads.socket = true;
        self.take_one(app, inc);
        app.reads.socket = false;
    }

    fn take_one(&mut self, app: &mut App, inc: server::Incoming) {
        // An agent connection's call: the scope, before anything else
        // (review.wait and game.wait_frame are not on its list, so are
        // never parked for it).
        let generation = (app.loads.generation(), app.reads.asked());
        app.reads.behind = None;
        if let scope::Actor::Agent(b) = &inc.actor {
            let b = b.clone();
            let id = inc.request.id.clone();
            // Its package writes are the session's in the journal.
            let by = format!("agent:{}", b.session);
            let r = crate::app::package_journal::as_by(&by, || {
                self.call_as(app, &b, &inc.request.method, inc.request.params.clone())
            });
            let Some(inc) = self.hold_for_load(app, generation, inc) else {
                return;
            };
            let inc = match later::Later::take(app, inc, r.is_err()) {
                Ok(later) => return self.later.push(later),
                Err(inc) => inc,
            };
            let Some(inc) = self.park_capture(inc, r.as_ref().ok()) else {
                return;
            };
            let Some(inc) = self.park_save(inc, r.as_ref().ok()) else {
                return;
            };
            return inc.answer(id.map(|id| match r {
                Ok(v) => Response::ok(id, v),
                Err(e) => Response::err(id, e),
            }));
        }
        if let scope::Actor::Incursion(run) = &inc.actor {
            let active = app.incursion.session_run_id();
            if let Some(e) = scope::incursion_refusal(&inc.request, run, active.as_deref()) {
                return inc.answer(inc.request.id.clone().map(|id| Response::err(id, e)));
            }
        }
        // The Director's call: its three methods, and nothing the assistant's
        // `agent_gate` and `agent_watch` steps below would bound.
        if matches!(inc.actor, scope::Actor::Director)
            && let Some(e) = scope::director_refusal(&inc.request.method)
        {
            return inc.answer(inc.request.id.clone().map(|id| Response::err(id, e)));
        }
        // The assistant's call: the owner's API, but never an owner's verdict.
        let chat = matches!(inc.actor, scope::Actor::Chat);
        if chat && let Some(e) = scope::chat_call_refusal(&inc.request) {
            return inc.answer(inc.request.id.clone().map(|id| Response::err(id, e)));
        }
        // An open Agent request bounds the assistant's edits (app::agent_edit).
        // A tool's calls are bounded one by one ([`tools::gate`]).
        let tool = inc.request.method.starts_with("tools.");
        if chat && !tool && let Err(e) = app.agent_gate(&inc.request.method, &inc.request.params) {
            return inc.answer(inc.request.id.clone().map(|id| Response::err(id, e)));
        }
        let watch = if chat && !tool { app.agent_watch() } else { None };
        let parks = matches!(inc.request.method.as_str(), m::REVIEW_WAIT | m::GAME_WAIT_FRAME);
        if !parks || inc.request.id.is_none() {
            // `command.run` runs a row's method under the assistant's scope too.
            self.commands.chat = chat && !tool;
            // A socket call's package writes are an agent's in the journal
            // (`app::package_journal`); the window's own are the owner's.
            let by = match inc.actor {
                scope::Actor::Chat => "chat",
                scope::Actor::Director => "director",
                scope::Actor::Incursion(_) => "incursion",
                _ => "agent",
            };
            let mut r = crate::app::package_journal::as_by(by, || {
                if matches!(inc.actor, scope::Actor::Director | scope::Actor::Incursion(_)) {
                    director::as_director(|| self.handle(app, inc.request.clone()))
                } else {
                    self.handle(app, inc.request.clone())
                }
            });
            self.commands.chat = false;
            if let Some(w) = watch {
                app.agent_attribute(w, &inc.request.method, &inc.request.params, &mut r);
            }
            let Some(inc) = self.hold_for_load(app, generation, inc) else {
                return;
            };
            let inc = match later::Later::take(app, inc, r.as_ref().is_some_and(|r| r.error.is_some())) {
                Ok(later) => return self.later.push(later),
                Err(inc) => inc,
            };
            let said = r.as_ref().and_then(|x| x.result.as_ref());
            // What a tool did is on the assistant's card.
            if chat && inc.request.method == "tools.call" && let Some(said) = said {
                app.assistant_ran(&inc.request.params, said);
            }
            let inc = match assistant::Held::take(inc, said) {
                Ok(held) => return self.asks.push(held),
                Err(inc) => inc,
            };
            let Some(inc) = self.park_capture(inc, said) else {
                return;
            };
            let Some(inc) = self.park_save(inc, said) else {
                return;
            };
            return inc.answer(r);
        }
        // A frame wait: the frame there now answers it, else it is parked.
        if inc.request.method == m::GAME_WAIT_FRAME {
            let (inc, reply) = match game_wait::Parked::take(app, inc) {
                Ok(parked) => return self.frame_waits.push(parked),
                Err(answered) => answered,
            };
            let id = inc.request.id.clone().expect("a request with an id, checked above");
            return inc.answer(Some(match reply {
                Ok(v) => Response::ok(id, v),
                Err(e) => Response::err(id, e),
            }));
        }
        // The shape check, and the answer as the list is now.
        let (inc, reply) = match self.call(app, m::REVIEW_WAIT, inc.request.params.clone()) {
            Ok(v) if v["resolved"] == false => match review::Parked::take(app, inc) {
                Ok(parked) => return self.waits.push(parked),
                Err(answered) => answered,
            },
            reply => (inc, reply),
        };
        let id = inc.request.id.clone().expect("a request with an id, checked above");
        inc.answer(Some(match reply {
            Ok(v) => Response::ok(id, v),
            Err(e) => Response::err(id, e),
        }));
    }

    /// Parks a `shell.capture` the window has been asked to draw, until
    /// its frame is in ([`Self::settle_waits`]); any other call comes back
    /// to be answered.
    fn park_capture(&mut self, inc: server::Incoming, reply: Option<&Value>) -> Option<server::Incoming> {
        let pending = matches!(inc.request.method.as_str(), m::SHELL_CAPTURE | m::TOOLS_CALL)
            && reply.is_some_and(|v| v["pending"] == true);
        if !pending || inc.request.id.is_none() {
            return Some(inc);
        }
        let path = reply.and_then(|v| v["path"].as_str()).unwrap_or_default().to_owned();
        self.captures.push((inc, path));
        None
    }

    /// Parks a `mix.save` that waits for the game's tags.
    fn park_save(&mut self, inc: server::Incoming, reply: Option<&Value>) -> Option<server::Incoming> {
        let waits = reply.filter(|v| inc.request.method == m::MIX_SAVE && v["waits"] == true).and_then(|v| v["mix"].as_u64());
        let Some(mix) = waits.filter(|_| inc.request.id.is_some()) else {
            return Some(inc);
        };
        self.saves.push((inc, mix));
        None
    }

    /// Answers the parked `mix.save` calls whose sound is saved.
    fn settle_saves(&mut self, app: &mut App) {
        for (inc, mix) in std::mem::take(&mut self.saves) {
            let Some(saved) = app.mix_saved_later(mix) else {
                self.saves.push((inc, mix));
                continue;
            };
            let id = inc.request.id.clone();
            let reply = mix::saved_answer(saved);
            inc.answer(id.map(|id| match reply {
                Ok(v) => Response::ok(id, v),
                Err(e) => Response::err(id, e),
            }));
        }
    }

    /// Answers the parked `review.wait` calls whose verdict is in, and the
    /// `game.wait_frame` calls whose frame is in, or whose time is up,
    /// then steps the sweeps. The window runs this between frames and
    /// `h2studio --serve` each turn ([`Self::pump`], [`Self::serve_once`]).
    pub fn settle_waits(&mut self, app: &mut App) {
        app.poll_assistant();
        self.waits.retain(|parked| !parked.settle(app));
        self.frame_waits.retain(|parked| !parked.settle(app));
        self.asks.retain(|held| !held.settle(app));
        self.settle_saves(app);
        // The owner pressed the button of a step the assistant was refused.
        for errand in std::mem::take(&mut app.assistant.errands) {
            let went = self.call(app, &errand.method, errand.params.clone());
            app.assistant_errand_done(&errand, went.map(|_| ()).map_err(|e| e.message));
        }
        if let Some((_, path)) = self.captures.first()
            && let Some(reply) = shell_capture::window_answer(app, path)
        {
            let (inc, _) = self.captures.remove(0);
            let reply = if inc.request.method == m::TOOLS_CALL {
                reply.map(|drawn| tools::window_picture(app, drawn))
            } else {
                reply
            };
            if let Some(id) = inc.request.id.clone() {
                inc.answer(Some(match reply {
                    Ok(v) => Response::ok(id, v),
                    Err(e) => Response::err(id, e),
                }));
            }
        }
        self.step_sweeps(app);
    }

    /// How many `review.wait` calls are parked.
    pub fn waiting(&self) -> usize {
        self.waits.len()
    }

    /// How many `game.wait_frame` calls are parked.
    pub fn frame_waiting(&self) -> usize {
        self.frame_waits.len()
    }
}

/// `get_started.*`: Home's state, its Carry on and its **Where you were**
/// (`ui/screens/home/`, `app/restore.rs`, `app/work.rs`).
fn get_started(app: &mut App, method: &str, p: &P) -> Reply {
    match method {
        m::GET_STARTED_READ => Ok(json!({
            "home": app.home_front(),
            "attention": app.home_attention().into_iter()
                .map(|r| json!({"message": r.message, "action": r.action.label()}))
                .collect::<Vec<_>>(),
            "content": app.content_summary().json(),
            "safe_start": app.frame.safe_start.as_ref().map(|offer| offer.json()),
            "continue": app.continue_check().map(|plan| plan.json()),
            "continue_failed": app.continue_failed(),
            "work": app.work_json(),
        })),
        m::GET_STARTED_OPEN => {
            let id = p.str("id")?;
            let title = app.work_title(id).map_err(|why| err(code::REFUSED, why))?;
            app.dispatch(crate::app::Action::OpenWork { id: id.to_owned(), landed: false });
            Ok(json!({"opening": title}))
        }
        m::GET_STARTED_FORGET => {
            let id = p.str("id")?;
            let title = app.work_title(id).map_err(|why| err(code::REFUSED, why))?;
            app.work_forget(id).map_err(|why| err(code::REFUSED, why))?;
            Ok(json!({"forgotten": title}))
        }
        m::GET_STARTED_CONTINUE => {
            let plan = app.continue_session().map_err(|why| err(code::REFUSED, why))?;
            Ok(json!({"continue": plan.json(), "home": app.home_front(), "tool": tool_name(app.tool)}))
        }
        _ => Err(err(code::METHOD_NOT_FOUND, format!("no method {method}"))),
    }
}

/// `session.safe_start`: Home's Start safe ([`App::keep_safe_start`]) or
/// Restore last session ([`App::restore_after_crash`]).
fn safe_start(app: &mut App, p: &P) -> Reply {
    let choice = p.str("choice")?;
    if !matches!(choice, "safe" | "restore") {
        return Err(err(code::INVALID_PARAMS, "choice is safe or restore"));
    }
    if app.frame.safe_start.is_none() {
        return Err(err(
            code::REFUSED,
            "no safe start is on offer: ick offers one only after a run that did not end",
        ));
    }
    let restored = if choice == "safe" {
        app.keep_safe_start();
        false
    } else {
        app.restore_after_crash().map_err(|why| err(code::REFUSED, why))?
    };
    Ok(json!({
        "choice": choice,
        "restored": restored,
        "tool": tool_name(app.tool),
        "home": app.home_front(),
    }))
}

/// `session.methods`: the methods named by `prefix` and `match`, whole or
/// as one line each (`brief`).
fn methods_list(all: &[MethodDef], p: &P) -> Reply {
    let prefix = p.opt_str("prefix")?.map(str::to_lowercase);
    let words: Vec<String> = p
        .opt_str("match")?
        .map(|w| w.to_lowercase().split_whitespace().map(str::to_owned).collect())
        .unwrap_or_default();
    let brief = p.bool("brief")?;
    let kept = all.iter().filter(|d| {
        let name = d.name.to_lowercase();
        let text = format!("{name} {}", d.summary.to_lowercase());
        prefix.as_deref().is_none_or(|x| name.starts_with(x)) && words.iter().all(|w| text.contains(w))
    });
    Ok(Value::Array(
        kept.map(|d| {
            if brief {
                json!({
                    "name": d.name,
                    "help": one_line(d.summary),
                    "status": if d.planned.is_some() { "planned" } else { "ready" },
                })
            } else {
                describe(d)
            }
        })
        .collect(),
    ))
}

/// A summary's first sentence, cut at 140 characters.
fn one_line(summary: &str) -> String {
    let first = summary.split(". ").next().unwrap_or(summary).trim_end_matches('.');
    if first.chars().count() <= 140 {
        return first.to_owned();
    }
    let cut: String = first.chars().take(139).collect();
    format!("{}…", cut.trim_end())
}

/// A method's `session.methods` entry.
pub fn describe(d: &MethodDef) -> Value {
    let parse = |s: &str| serde_json::from_str::<Value>(s).unwrap_or_else(|_| Value::from(s));
    let mut v = json!({
        "name": d.name,
        "summary": d.summary,
        "params": parse(d.params),
        "result": parse(d.result),
        "example": parse(d.example),
        "status": if d.planned.is_some() { "planned" } else { "ready" },
    });
    if let Some(lane) = d.planned {
        v["lane"] = json!(lane);
    }
    v
}

/// Refuses params the method's shape does not name, and missing required
/// ones.
fn check_params(d: &MethodDef, params: &Value) -> Result<(), RpcError> {
    let keys = shape_keys(d.params);
    let obj = params.as_object().expect("an object by now");
    let unknown: Vec<&String> = obj
        .keys()
        .filter(|k| !keys.iter().any(|(n, _)| n == *k))
        .collect();
    if !unknown.is_empty() {
        let names: Vec<_> = keys.iter().map(|(n, _)| n.as_str()).collect();
        return Err(err(
            code::INVALID_PARAMS,
            format!(
                "{}: unknown param {} (it takes: {})",
                d.name,
                unknown
                    .iter()
                    .map(|k| k.as_str())
                    .collect::<Vec<_>>()
                    .join(", "),
                if names.is_empty() {
                    "nothing".to_owned()
                } else {
                    names.join(", ")
                }
            ),
        ));
    }
    if let Some((missing, _)) = keys
        .iter()
        // Present counts as given: null is a value (a reference set to none).
        .find(|(k, req)| *req && !obj.contains_key(k.as_str()))
    {
        return Err(err(
            code::INVALID_PARAMS,
            format!("{}: {missing} is required", d.name),
        ));
    }
    Ok(())
}

pub fn tool_name(t: crate::ToolKind) -> &'static str {
    match t {
        crate::ToolKind::Scenario => "scenario",
        crate::ToolKind::Playlists => "playlists",
        crate::ToolKind::UiScreens => "ui-screens",
        crate::ToolKind::Tags => "tags",
        crate::ToolKind::Hud => "hud",
        crate::ToolKind::Scripts => "scripts",
        crate::ToolKind::Textures => "textures",
        crate::ToolKind::Package => "package",
    }
}
