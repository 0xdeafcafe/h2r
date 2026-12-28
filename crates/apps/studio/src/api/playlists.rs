//! `playlist.*`: the open playlist file (`multiplayer_hopper.dat`), edited
//! through [`PlaylistEdit`]s, the same edits as the playlist table's row
//! buttons and weights. Opening is `doc.open {"playlists": ...}`.
//!
//! Playlists are a Live admin's tool: each method refuses with
//! `data: {scope: "live", why: "not_admin", method}` unless the signed-in
//! Live account is one of Live's admins (`app/live_account.rs`).

use agent_proto::RpcError;
use hopper_edit::map_variants::{level_name, levels};
use hopper_edit::players::{self, Players};
use hopper_edit::{model, presets};
use live_proto::hopper::{HOPPERS, defaults};
use serde_json::{Value, json};
use studio_proto::{code, method as m};

use super::scenario::refused;
use super::{P, Reply, err};
use crate::App;
use crate::app::playlist_live::PlaylistLiveAction;
use crate::app::{Action, PlaylistEdit, playlist_variants};

fn playlist(app: &App, p: &P) -> Result<usize, RpcError> {
    if !app.hoppers.is_open() {
        return Err(err(
            code::NO_DOCUMENT,
            "no playlist file is open: doc.open {\"playlists\": \"<path>|default|blank\"}",
        ));
    }
    let i = p.usize("playlist")?;
    if i >= HOPPERS {
        return Err(err(
            code::INVALID_PARAMS,
            format!("playlist: 0..{} , not {i}", HOPPERS - 1),
        ));
    }
    Ok(i)
}

/// `map`: a level's map id, its name or its file.
fn level(p: &P) -> Result<Option<u32>, RpcError> {
    let Some(v) = p.get("map") else { return Ok(None) };
    let found = match (v.as_u64(), v.as_str()) {
        (Some(id), _) => levels().find(|(level, _)| u64::from(*level) == id),
        (_, Some(name)) => levels().find(|(id, title)| {
            title.eq_ignore_ascii_case(name) || defaults::map_file(*id).is_some_and(|file| file.eq_ignore_ascii_case(name))
        }),
        _ => None,
    };
    found.map(|(id, _)| Some(id)).ok_or_else(|| err(code::INVALID_PARAMS, format!("no multiplayer level {v} (playlist.list lists them)")))
}

/// `players`: `{fewest, most}`, and `teams` for a playlist in teams.
fn sizes(p: &P) -> Result<Option<Players>, RpcError> {
    let Some(v) = p.get("players") else { return Ok(None) };
    let p = P(v);
    let n = |k: &str| Ok::<_, RpcError>(u32::try_from(p.u64(k)?).unwrap_or(u32::MAX));
    let (fewest, most) = (n("fewest")?, n("most")?);
    Ok(Some(if p.has("teams") { Players::Teams { teams: n("teams")?, fewest, most } } else { Players::Alone { fewest, most } }))
}

fn sizes_json(h: &model::EditHopper) -> Value {
    let Some(size) = players::of(h) else { return Value::Null };
    let (teams, fewest, most) = match size {
        Players::Alone { fewest, most } => (None, fewest, most),
        Players::Teams { teams, fewest, most } => (Some(teams), fewest, most),
    };
    json!({"teams": teams, "fewest": fewest, "most": most, "words": size.words()})
}

/// The playlists Live serves: `playlist.live.*`.
fn live(app: &mut App, method: &str, p: &P) -> Reply {
    let action = match method {
        m::PLAYLIST_LIVE_OPEN => PlaylistLiveAction::Open,
        m::PLAYLIST_LIVE_CHANGES => PlaylistLiveAction::Compare,
        m::PLAYLIST_LIVE_PUBLISH => {
            // The caller names the playlists it saw replaced.
            let seen = p.str("seen")?;
            if app.playlist_live.hash().as_deref() != Some(seen) {
                return Err(err(code::REFUSED, "seen is not what playlist.live.changes answered last: read the changes again"));
            }
            PlaylistLiveAction::Publish
        }
        _ => PlaylistLiveAction::PutBack,
    };
    run(app, Action::PlaylistLive(action))?;
    let mut answer = app.playlist_live_json();
    if let Some(Ok(words)) = &app.playlist_live.last {
        answer["words"] = json!(words);
    }
    Ok(answer)
}

fn run(app: &mut App, a: Action) -> Result<Vec<String>, RpcError> {
    app.perform(a, false).map_err(refused)
}

fn entries(app: &App, i: usize) -> usize {
    app.hoppers.hoppers().map_or(0, |h| h[i].records.len())
}

/// The refusal of a `playlist.*` call by an account that is not a Live
/// admin, or by no account.
pub(crate) fn not_admin(method: &str) -> RpcError {
    let mut e = err(
        code::REFUSED,
        format!("{method} is a Live admin's: sign in to Live as an admin (the Live menu)"),
    );
    e.data = Some(json!({"scope": "live", "why": "not_admin", "method": method}));
    e
}

pub fn call(app: &mut App, method: &str, p: &P) -> Reply {
    let known = matches!(
        method,
        m::PLAYLIST_LIST
            | m::PLAYLIST_GET
            | m::PLAYLIST_SET
            | m::PLAYLIST_ENTRY
            | m::PLAYLIST_ENTRY_VARIANT
            | m::PLAYLIST_LIVE_OPEN
            | m::PLAYLIST_LIVE_CHANGES
            | m::PLAYLIST_LIVE_PUBLISH
            | m::PLAYLIST_LIVE_RESTORE
    );
    if known && !app.live_account.admin_now() {
        return Err(not_admin(method));
    }
    match method {
        m::PLAYLIST_LIVE_OPEN | m::PLAYLIST_LIVE_CHANGES | m::PLAYLIST_LIVE_PUBLISH | m::PLAYLIST_LIVE_RESTORE => {
            live(app, method, p)
        }
        m::PLAYLIST_LIST => {
            let Some(hs) = app.hoppers.hoppers() else {
                return Err(err(
                    code::NO_DOCUMENT,
                    "no playlist file is open: doc.open {\"playlists\": ...}",
                ));
            };
            Ok(json!({
                "path": app.hoppers.path().map(|p| p.display().to_string()),
                "dirty": app.hoppers.is_dirty(),
                "playlists": hs.iter().enumerate().map(|(i, h)| json!({
                    "playlist": i, "title": h.title, "type": h.hopper_type, "entries": h.records.len(),
                    "unused": model::is_unused(h), "sort": players::sort(h), "players": sizes_json(h),
                })).collect::<Vec<_>>(),
                "templates": defaults::templates().iter().map(|t| json!({
                    "template": t.playlist_id, "title": t.title, "type": t.rules.hopper_type().raw(),
                })).collect::<Vec<_>>(),
                "maps": levels().map(|(id, name)| json!({"map": id, "name": name, "file": defaults::map_file(id)})).collect::<Vec<_>>(),
                "game_types": app.hoppers.variant_choices().into_iter().flat_map(|c| c.offered()).map(|(from, c)| json!({
                    "variant": c.label(), "from": from, "usable": c.usable(),
                })).collect::<Vec<_>>(),
                "presets": presets::PRESETS.iter().map(|p| json!({"preset": p.key, "label": p.label, "era": p.era})).collect::<Vec<_>>(),
                "errors": app.hoppers.errors(),
            }))
        }
        m::PLAYLIST_GET => {
            let i = playlist(app, p)?;
            app.refresh_playlist_map_variants();
            let h = &app.hoppers.hoppers().expect("open")[i];
            let chances = model::chances(h);
            Ok(json!({
                "playlist": i,
                "title": h.title,
                "description": h.description,
                "type": h.hopper_type,
                "sort": players::sort(h),
                "players": sizes_json(h),
                "entries": h.records.iter().enumerate().map(|(j, r)| json!({
                    "entry": j,
                    "map": r.id,
                    "level": level_name(r.id),
                    "string": r.string,
                    "weight": r.dwords[0],
                    "chance": chances.get(j),
                    "variant": r.variant.as_ref().map(|v| json!({"name": v.name, "engine": v.engine, "team": v.team})),
                    "map_variant": playlist_variants::json_of(app.hoppers.map_variants(), r),
                })).collect::<Vec<_>>(),
                "errors": model::hopper_errors(h),
            }))
        }
        m::PLAYLIST_SET => {
            let playlist = playlist(app, p)?;
            let mut edits = Vec::new();
            if let Some(t) = p.opt_str("title")? {
                edits.push(PlaylistEdit::Title {
                    playlist,
                    text: t.to_owned(),
                });
            }
            if let Some(t) = p.opt_str("description")? {
                edits.push(PlaylistEdit::Description {
                    playlist,
                    text: t.to_owned(),
                });
            }
            if let Some(players) = sizes(p)? {
                edits.push(PlaylistEdit::Players { playlist, players });
            }
            if let Some(key) = p.opt_str("preset")? {
                if !edits.is_empty() || p.has("template") {
                    return Err(err(code::INVALID_PARAMS, "preset sets the title, the description, the players and the entries: give it alone"));
                }
                edits.push(app.playlist_preset(playlist, key).map_err(|why| err(code::REFUSED, why))?);
            }
            // The kind goes first, so a new playlist's text can be set in
            // the same call.
            if let Some(t) = p.opt_u64("template")? {
                edits.insert(
                    0,
                    PlaylistEdit::Kind {
                        playlist,
                        template: u32::try_from(t).unwrap_or(u32::MAX),
                    },
                );
            }
            if p.get("clear").is_some() && p.bool("clear")? {
                edits = vec![PlaylistEdit::Clear { playlist }];
            }
            // Undo removal: a cleared playlist back as it was, before Save.
            if p.get("restore").is_some() && p.bool("restore")? {
                edits = vec![PlaylistEdit::Restore { playlist }];
            }
            if edits.is_empty() {
                return Err(err(
                    code::INVALID_PARAMS,
                    "playlist.set takes title, description, players, preset, template (a playlist.list template), clear or restore",
                ));
            }
            // Text too long for its field refuses the whole call, before
            // any of it applies.
            if let Some(why) = edits.iter().find_map(PlaylistEdit::text_refusal) {
                return Err(err(code::REFUSED, why));
            }
            // So does any other edit that would not take, on a copy.
            let mut tried = app.hoppers.hoppers().expect("open")[playlist].clone();
            for e in &edits {
                e.apply_to(&mut tried).map_err(|why| err(code::REFUSED, why))?;
            }
            for e in edits {
                run(app, Action::EditPlaylist(e))?;
            }
            let h = &app.hoppers.hoppers().expect("open")[playlist];
            Ok(json!({ "playlist": playlist, "title": h.title, "description": h.description, "players": sizes_json(h) }))
        }
        m::PLAYLIST_ENTRY => {
            let playlist = playlist(app, p)?;
            let entry = || p.usize("entry");
            let edit = match p.str("op")? {
                "show" => {
                    app.dispatch(Action::OpenPage("playlists".into()));
                    app.hopper_selected = playlist;
                    return Ok(json!({ "entries": entries(app, playlist) }));
                }
                "add" => PlaylistEdit::Add { playlist, map: level(p)? },
                "duplicate" => PlaylistEdit::Duplicate {
                    playlist,
                    entry: entry()?,
                },
                "remove" => PlaylistEdit::Remove {
                    playlist,
                    entry: entry()?,
                },
                "move" => PlaylistEdit::Move {
                    playlist,
                    entry: entry()?,
                    to: p.usize("to")?,
                },
                "weight" => PlaylistEdit::Weight {
                    playlist,
                    entry: entry()?,
                    weight: u32::try_from(p.u64("weight")?).unwrap_or(u32::MAX),
                },
                "map" => PlaylistEdit::Map {
                    playlist,
                    entry: entry()?,
                    map: level(p)?.ok_or_else(|| err(code::INVALID_PARAMS, "map: a level's map id, name or file"))?,
                },
                "map_variant" => {
                    app.refresh_playlist_map_variants();
                    let variant = p
                        .opt_str("map_variant")?
                        .map(|name| app.playlist_map_variant(name))
                        .transpose()
                        .map_err(|why| err(code::INVALID_PARAMS, why))?;
                    PlaylistEdit::MapVariant { playlist, entry: entry()?, variant }
                }
                other => {
                    return Err(err(
                        code::INVALID_PARAMS,
                        format!("op: show, add, duplicate, remove, move, weight, map or map_variant, not {other:?}"),
                    ));
                }
            };
            run(app, Action::EditPlaylist(edit))?;
            Ok(json!({ "entries": entries(app, playlist) }))
        }
        m::PLAYLIST_ENTRY_VARIANT => {
            let h = playlist(app, p)?;
            let e = p.usize("entry")?;
            if e >= entries(app, h) {
                return Err(err(
                    code::INVALID_PARAMS,
                    format!("playlist {h} has no entry {e}"),
                ));
            }
            // A game type playlist.list lists.
            if let Some(name) = p.opt_str("variant")? {
                let found = app.hoppers.variant_choices().and_then(|c| c.offered().find(|(_, c)| c.label() == name).map(|(_, c)| c.variant.clone()));
                let v = found.ok_or_else(|| err(code::INVALID_PARAMS, format!("no game type {name:?} (playlist.list lists them)")))?;
                run(app, Action::SetEntryVariant(h, e, Box::new(v.clone())))?;
                return Ok(json!({ "variant": v.name() }));
            }
            // The entry plays a rules script: the one open in the script
            // editor, or a starter by name (rules.get's starters).
            let script = p.str("script")?;
            let source = if script == "open" {
                app.rules.text.clone()
            } else {
                crate::app::rules_edit::find_starter(script)
                    .map(|(_, src)| src.to_string())
                    .ok_or_else(|| {
                        err(
                            code::INVALID_PARAMS,
                            format!("no built-in or example script named {script} (rules.get's starters), or \"open\""),
                        )
                    })?
            };
            let ir = rules::compile(&source)
                .map_err(|why| err(code::REFUSED, format!("the script does not build: {why}")))?;
            let v = variants::portable::record_for_named(&ir, &ir.header.name, &[])
                .map_err(|why| err(code::REFUSED, why.to_string()))?;
            run(app, Action::SetEntryVariant(h, e, Box::new(v.clone())))?;
            Ok(json!({ "variant": v.name() }))
        }
        _ => Err(err(code::METHOD_NOT_FOUND, format!("no method {method}"))),
    }
}
