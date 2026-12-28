//! The game side of the fan-out ([`super::Play::fan_out`],
//! docs/apps/studio/live-editors.md): each frame it takes the document's
//! changes, has `app::live` route them, and carries out each delivery
//! over the link. A Pending row says its fan-out class (`class`) beside
//! its effect. What a write is, is [`super::tag_diff`]'s.
use super::link::Purpose;
use super::playtest::Waiting;
pub use super::effect::{Effect, effect, row};
pub(crate) use super::tag_diff::*;
use super::raw_sync;
use crate::app::App;
use crate::app::live::{Change, Class, Host, Route, Target, View};
use serde_json::Value;

/// The scenario session's revisions, as the fan-out compares them: the
/// open document, its edits (and selection), and each block's layout.
fn scenario_seen(app: &App) -> (u64, u64, u64) {
    use std::hash::{DefaultHasher, Hash, Hasher};
    let mut h = DefaultHasher::new();
    if let Some(s) = app.session.scenario() {
        for b in &s.blocks {
            b.layout_rev().hash(&mut h);
        }
    }
    (app.session.world_rev(), app.session.markers_rev(), h.finish())
}

impl super::Play {
    /// Where the game view's changes go: Studio's own game, an attached
    /// one (in Edit or not), or none.
    pub(crate) fn live_target(&self) -> Target {
        if !self.is_paired() || (self.own_game() && self.package_preview.is_some()) {
            Target::Off
        } else if self.own_game() {
            Target::Own
        } else {
            Target::Attached {
                edit: self.live_edits,
            }
        }
    }

    /// Once a frame, after the edits are pushed: takes every write path's
    /// changes (the tag document's own; the scenario session's and the raw
    /// documents' by their revisions), routes them by class
    /// (`app::live::route`) and carries out the game's deliveries. Field
    /// and Raw deliveries are one send of what the documents hold
    /// (`edit.batch`, the raw edits); a Shape delivery is that send and,
    /// for what it leaves under After reload, one play-copy reload; a
    /// Host delivery is the source's reload method. A delivery the game
    /// cannot take stays a Pending row.
    pub(crate) fn fan_out(&mut self, app: &mut App) {
        let target = self.live_target();
        app.live.set_target(target);
        for change in app.tags.take_changes() {
            app.live.emit(change);
        }
        see_documents(app);
        if target == Target::Off {
            app.live.owed = Default::default();
        }
        let mut written = Vec::new();
        for d in app.live.flush() {
            if target == Target::Own && d.view == View::Game && d.route == Route::EditBatch {
                written.push(d.change.clone());
            }
            match d.route {
                Route::Reread | Route::Pending => {}
                // The own game, and an attached game in Edit (the only
                // targets these routes are given for), take them on this
                // frame: a drag reaches the game as it goes, one send in
                // flight at a time.
                Route::EditBatch | Route::RawEdit => {
                    app.live.owed.send = true;
                }
                Route::BuildLoad => {
                    app.live.owed.send = true;
                    app.live.owed.build = true;
                }
                Route::HostReload(host) => match reload_method(host) {
                    Some(method) if self.has_method(method) => {
                        let purpose = if host == Host::Rules {
                            Purpose::Rules
                        } else {
                            Purpose::Other
                        };
                        self.call(method, d.change.params.clone(), purpose);
                    }
                    _ => app.live.hold_refused(d.change),
                },
            }
        }
        if app.live.owed.send && !self.defer_warm_edits(app) && !self.edits.interrupted_write() {
            app.live.owed.send = false;
            // An attached game put back in View since the change sends nothing.
            let send = !matches!(target, Target::Attached { edit: false });
            self.refresh_pending(app, send);
        }
        if app.live.owed.build && !app.live.owed.send && !self.edits.interrupted_write() {
            app.live.owed.build = false;
            let after_reload = app.pairing.pending.iter().any(|r| {
                Class::of_row(r) == Class::Shape && Effect::is_reload(r)
            });
            // After Stop a layout reload places the player again. Leave it
            // pending for Play.
            if after_reload
                && app.pairing.play_state != super::warm::PlayState::Warm
                && target == Target::Own
                && self.waiting == Waiting::Idle
                && self.reload_copy.is_none()
            {
                if let Err(why) = self.reload_unasked(app) {
                    app.error(format!("the layout change stays in Patches: {why}"));
                }
            }
        }
        publish_held(app);
        // What the game does not show of its own after the writes it took.
        self.subject_follow(app, &written);
        self.try_follow(app, &written, std::time::Instant::now());
        self.subject_update(app);
    }
}

/// Reports the scenario session's and the raw documents' writes as
/// changes, by their revisions: a block's layout is Shape, other scenario
/// edits Field, geometry and pixels Raw. A new document is not a write.
fn see_documents(app: &mut App) {
    let raw = raw_sync::doc_rev(app);
    if app.live.seen.raw.replace(raw).is_some_and(|r| r != raw) {
        let change = Change::new(Class::Raw, None, Vec::new(), "geometry and pixels");
        app.live.emit(change);
    }
    let now = scenario_seen(app);
    let before = app.live.seen.scenario.replace(now);
    if let Some((world, markers, layouts)) = before
        && world == now.0
    {
        let tag = app.session.scenario().map(|s| s.tag);
        if layouts != now.2 {
            app.live
                .emit(Change::new(Class::Shape, tag, Vec::new(), "placement layout"));
        } else if markers != now.1 {
            app.live
                .emit(Change::new(Class::Field, tag, Vec::new(), "placements"));
        }
    }
}

/// Puts the held Host changes in Pending, as rows of class `host`, and
/// takes out the rows of those that went.
fn publish_held(app: &mut App) {
    let rows = app.live.held_rows(|c| match c.host.and_then(crate::app::live::reload_method) {
        None => Host::NO_RELOAD,
        Some(_) => "reloaded in the game once the pairing is in Edit",
    });
    let shown: Vec<&Value> = app
        .pairing
        .pending
        .iter()
        .filter(|r| r["doc"] == "host")
        .collect();
    if shown.len() == rows.len() && shown.iter().zip(&rows).all(|(a, b)| *a == b) {
        return;
    }
    app.pairing.pending.retain(|r| r["doc"] != "host");
    app.pairing.pending.extend(rows);
}

/// The fan-out on the invented game (docs/apps/studio/live-editors.md, LE1).
#[cfg(all(test, unix))]
mod fan_out_tests {
    use std::sync::Arc;
    use std::sync::atomic::{AtomicU32, Ordering};

    use agent::Access;
    use agent_proto::Endpoint;
    use agent_proto::sim::SessionKind;
    use agent_proto::sim::method::MAP_RELOAD;
    use serde_json::{Value, json};

    use crate::app::live::{Change, Class, Host, Route, View};
    use crate::app::{Action, App, BlockOp, TagAction, tag_tests};
    use crate::play::Play;
    use crate::play::testing::Temp;
    use crate::play::testing::fake::{Game, until};

    /// The invented game with `render.reload` counted, and the editor
    /// paired with it over the tag fixture; `own` makes it Studio's own.
    fn paired(name: &str, own: bool) -> (Temp, Game, App, Play, Arc<AtomicU32>) {
        paired_with(name, own, |_| {})
    }

    /// [`paired`], with `extra` given the game before the pairing reads its methods.
    fn paired_with(
        name: &str,
        own: bool,
        extra: impl FnOnce(&Game),
    ) -> (Temp, Game, App, Play, Arc<AtomicU32>) {
        let t = Temp::new(name);
        let game = Game::start(name, "example", SessionKind::Local);
        extra(&game);
        let reloads = Arc::new(AtomicU32::new(0));
        let counted = Arc::clone(&reloads);
        game.agent.add_method(
            agent_proto::hot::method::RENDER_RELOAD,
            Access::Act,
            move |_| {
                counted.fetch_add(1, Ordering::SeqCst);
                Ok(json!({}))
            },
        );
        let (mut app, _, _) = tag_tests::app(&t.0);
        let mut play = Play::new();
        play.pair(&mut app, Endpoint::Unix(game.path.clone()));
        until(&mut play, &mut app, "game identity and journal", |p, a| {
            p.edits.journal_ready && p.edit_refusal(a).is_none()
        });
        if own {
            play.child_endpoint = play.endpoint().cloned();
        }
        (t, game, app, play, reloads)
    }

    fn speed(app: &mut App) {
        let action =
            crate::app::tag_api::set_field(&app.tags, tag_tests::weap_id(), "speed", &json!(4.5))
                .unwrap();
        app.dispatch(Action::Tag(action));
    }

    fn remove_part(app: &mut App) {
        part_op(app, BlockOp::Remove(0));
    }

    fn part_op(app: &mut App, op: BlockOp) {
        let field = app
            .tags
            .layout(tag_tests::weap_id())
            .unwrap()
            .field_at(8)
            .unwrap()
            .clone();
        let tags::registry::Kind::Block(layout) = &field.kind else {
            panic!("the weapon's parts are a block")
        };
        app.dispatch(Action::Tag(TagAction::Block {
            tag: tag_tests::weap_id(),
            pair: tag_tests::WEAP + 8,
            layout: layout.clone(),
            op,
        }));
    }

    fn frames(play: &mut Play, app: &mut App, n: usize) {
        for _ in 0..n {
            play.update(app);
            std::thread::sleep(std::time::Duration::from_millis(5));
        }
    }

    fn delivered(app: &App, view: View, class: Class) -> Vec<Route> {
        app.live
            .delivered()
            .iter()
            .filter(|(v, _, c)| *v == view && *c == class)
            .map(|(_, r, _)| *r)
            .collect()
    }

    #[test]
    fn a_package_preview_keeps_draft_fields_and_host_changes_out_of_the_game() {
        let (_t, game, mut app, mut play, reloads) = paired("package-fields", true);
        play.package_preview = Some(crate::play::launch::PackageMap::new("example").unwrap());
        assert!(play.map_refusal(&app).unwrap().contains("built package"));
        speed(&mut app);
        app.live.emit(Change::host(Host::Shader, json!({}), "draft shader"));
        frames(&mut play, &mut app, 4);
        assert!(game.calls("edit.batch").is_empty());
        assert_eq!(reloads.load(Ordering::SeqCst), 0);
        assert!(delivered(&app, View::Game, Class::Field).is_empty());
    }

    /// A field write to the own game is one `edit.batch`, sent with no
    /// click, and one Preview re-read.
    #[test]
    fn a_field_write_is_one_batch_in_the_own_game() {
        let (_t, game, mut app, mut play, _) = paired("fan-field-own", true);
        speed(&mut app);
        until(&mut play, &mut app, "the field's batch", |p, _| {
            game.calls("edit.batch").len() == 1 && p.edits.sent.is_none()
        });
        frames(&mut play, &mut app, 20);
        assert_eq!(game.calls("edit.batch").len(), 1);
        assert_eq!(game.calls("edit.batch")[0]["writes"].as_array().unwrap().len(), 1);
        assert_eq!(delivered(&app, View::Game, Class::Field), vec![Route::EditBatch]);
        assert_eq!(delivered(&app, View::Preview, Class::Field), vec![Route::Reread]);
    }

    /// A field of the BSP the game has loaded goes to the own game as one
    /// `edit.batch` of `writes` by guest address, applied in memory: no
    /// `raw` entries and no `map.reload`
    /// (docs/apps/studio/realtime-edits.md, "Inactive BSPs").
    #[test]
    fn a_loaded_bsp_field_is_a_batch_not_a_reload() {
        let t = Temp::new("fan-loaded-bsp");
        let game = Game::start("fan-loaded-bsp", "regions", SessionKind::Local);
        let (bytes, [first, _, _]) = tag_tests::bsp_fixture();
        let (mut app, _, _) =
            tag_tests::app_with_registry(&t.0, bytes, tags::registry::Registry::builtin());
        // The game runs this very map: the same cache checksum.
        game.edits.lock().unwrap().checksum = app.session.source_checksum().unwrap();
        let mut play = Play::new();
        play.pair(&mut app, Endpoint::Unix(game.path.clone()));
        until(&mut play, &mut app, "game identity, journal and loaded BSP", |p, a| {
            p.edits.journal_ready && p.edit_refusal(a).is_none() && p.edits.bsp.loaded == Some(0)
        });
        play.child_endpoint = play.endpoint().cloned();
        let a = app.tags.tag(first).unwrap().clone();
        let space = a.bsp.unwrap().space;
        let radius = app.tags.pair(first, a.address + 0x8c).unwrap().1 + 0xc;
        app.dispatch(crate::fields::write_action(
            first,
            radius,
            9.0f32.to_le_bytes().to_vec(),
            "bounding_sphere_radius",
        ));
        until(&mut play, &mut app, "the BSP field's batch", |p, _| {
            game.calls("edit.batch").len() == 1 && p.edits.sent.is_none()
        });
        frames(&mut play, &mut app, 20);
        assert_eq!(game.calls("edit.batch").len(), 1, "the game took it: nothing more to send");
        let batch = &game.calls("edit.batch")[0];
        assert!(batch.get("raw").is_none(), "{batch}");
        let at = batch["writes"][0]["at"].as_u64().unwrap();
        let region = u64::from(space.virtual_base)..u64::from(space.virtual_base) + u64::from(space.size);
        assert!(region.contains(&at), "{at:#x} in the loaded BSP's region");
        assert!(game.calls(MAP_RELOAD).is_empty());
        assert!(
            !app.pairing.pending.iter().any(|r| r["doc"] == "tags"),
            "{:?}",
            app.pairing.pending
        );
    }

    /// The same write to an attached game in View is a Pending row of
    /// class `field`, and nothing is sent.
    #[test]
    fn a_field_write_is_a_pending_row_in_an_attached_game() {
        let (_t, game, mut app, mut play, _) = paired("fan-field-attached", false);
        speed(&mut app);
        until(&mut play, &mut app, "the pending field", |_, a| {
            a.pairing.pending.iter().any(|r| r["doc"] == "tags")
        });
        frames(&mut play, &mut app, 20);
        assert!(game.calls("edit.batch").is_empty());
        let row = app.pairing.pending.iter().find(|r| r["doc"] == "tags").unwrap();
        assert_eq!(row["class"], "field");
        assert_eq!(delivered(&app, View::Attached, Class::Field), vec![Route::Pending]);
        assert!(delivered(&app, View::Game, Class::Field).is_empty());
    }

    /// An attached game in Edit takes a field write from the fan-out, on
    /// the frame it is made, with no push interval coming due: a drag
    /// reaches it as it goes.
    #[test]
    fn a_field_write_goes_at_once_to_an_attached_game_in_edit() {
        use std::time::{Duration, Instant};
        let (_t, game, mut app, mut play, _) = paired("fan-field-attached-edit", false);
        play.live_edits = true;
        speed(&mut app);
        let deadline = Instant::now() + Duration::from_secs(30);
        while game.calls("edit.batch").is_empty() || play.edits.sent.is_some() {
            assert!(Instant::now() < deadline, "waiting for the field's batch");
            // Hold the pairing's own push off: only the fan-out may send.
            play.next_push = Some(Instant::now() + Duration::from_secs(60));
            play.update(&mut app);
            std::thread::sleep(Duration::from_millis(5));
        }
        assert_eq!(game.calls("edit.batch").len(), 1);
        assert_eq!(delivered(&app, View::Attached, Class::Field), vec![Route::EditBatch]);
    }

    /// A Host change is one reload call in the own game; in an attached
    /// game in View it is one Pending row of class `host` and no call,
    /// and it goes once the pairing is in Edit.
    #[test]
    fn a_host_change_is_one_reload_or_one_pending_row() {
        let (_t, _game, mut app, mut play, reloads) = paired("fan-host-own", true);
        app.live
            .emit(Change::host(Host::Shader, json!({}), "shader override"));
        until(&mut play, &mut app, "the reload", |_, _| {
            reloads.load(Ordering::SeqCst) == 1
        });
        frames(&mut play, &mut app, 20);
        assert_eq!(reloads.load(Ordering::SeqCst), 1);
        assert!(app.pairing.pending.iter().all(|r| r["doc"] != "host"));

        let (_t, _game, mut app, mut play, reloads) = paired("fan-host-attached", false);
        app.live
            .emit(Change::host(Host::Shader, json!({}), "shader override"));
        frames(&mut play, &mut app, 20);
        assert_eq!(reloads.load(Ordering::SeqCst), 0);
        let rows: Vec<&Value> = app
            .pairing
            .pending
            .iter()
            .filter(|r| r["doc"] == "host")
            .collect();
        assert_eq!(rows.len(), 1);
        assert_eq!(
            (rows[0]["class"].clone(), rows[0]["host"].clone()),
            (json!("host"), json!("shader"))
        );
        play.live_edits = true;
        until(&mut play, &mut app, "the held reload", |_, _| {
            reloads.load(Ordering::SeqCst) == 1
        });
        frames(&mut play, &mut app, 20);
        assert_eq!(reloads.load(Ordering::SeqCst), 1);
        assert!(app.pairing.pending.iter().all(|r| r["doc"] != "host"));
    }

    /// A Host source the game has no reload for waits in Pending in the
    /// own game too, saying so.
    #[test]
    fn a_host_source_without_a_reload_waits_in_pending() {
        let (_t, _game, mut app, mut play, reloads) = paired("fan-host-none", true);
        app.live.emit(Change::host(Host::Sound, json!({}), "host sound"));
        frames(&mut play, &mut app, 20);
        let row = app.pairing.pending.iter().find(|r| r["doc"] == "host").unwrap();
        assert_eq!(row["why"], Host::NO_RELOAD);
        assert_eq!(reloads.load(Ordering::SeqCst), 0);
    }

    /// A Ui change and a HUD kit change are each one call of their reload
    /// on the own game, with the change's params, and no Pending row.
    #[test]
    fn a_ui_or_hud_kit_change_is_one_reload_call() {
        use agent_proto::method::{HUD_KIT_RELOAD, UI_RELOAD};
        let seen = Arc::new(std::sync::Mutex::new(Vec::<(&str, Value)>::new()));
        let record = Arc::clone(&seen);
        let (_t, _game, mut app, mut play, _) = paired_with("fan-host-ui", true, move |game| {
            for name in [UI_RELOAD, HUD_KIT_RELOAD] {
                let seen = Arc::clone(&record);
                game.agent.add_method(name, Access::Act, move |p| {
                    seen.lock().unwrap().push((name, p));
                    Ok(json!({}))
                });
            }
        });
        let screens = json!({"screens": {"coop": "screen: coop\n"}});
        app.live.emit(Change::host(Host::Ui, screens.clone(), "a screen"));
        app.live.emit(Change::host(Host::HudKit, json!({}), "HUD kit"));
        until(&mut play, &mut app, "both reloads", |_, _| seen.lock().unwrap().len() == 2);
        frames(&mut play, &mut app, 20);
        let mut got = seen.lock().unwrap().clone();
        got.sort_by_key(|(n, _)| *n);
        assert_eq!(got, [(HUD_KIT_RELOAD, json!({})), (UI_RELOAD, screens)]);
        assert!(app.pairing.pending.iter().all(|r| r["doc"] != "host"));
    }

    /// A screen of the menus' map tried in the game: its file goes first,
    /// then the screen opens. What the game says is kept.
    #[test]
    fn a_screen_opens_in_the_game_with_its_file() {
        use agent_proto::method::{UI_OPEN, UI_RELOAD};
        let seen = Arc::new(std::sync::Mutex::new(Vec::<(&str, Value)>::new()));
        let record = Arc::clone(&seen);
        let (_t, _game, mut app, mut play, _) = paired_with("menu-open", true, move |game| {
            for name in [UI_RELOAD, UI_OPEN] {
                let seen = Arc::clone(&record);
                game.agent.add_method(name, Access::Act, move |p| {
                    seen.lock().unwrap().push((name, p));
                    Ok(json!({}))
                });
            }
        });
        // The invented game is in a level: its menu is said here.
        app.pairing.published = Some(json!({"state": "connected", "phase": "menu"}));
        app.flow_open("firefight").unwrap();
        until(&mut play, &mut app, "the screen", |_, a| a.ui_screens.in_game.json()["state"] == "open");
        let got = seen.lock().unwrap().clone();
        assert_eq!(got.iter().map(|(n, _)| *n).collect::<Vec<_>>(), [UI_RELOAD, UI_OPEN]);
        assert!(got[0].1["screens"]["firefight"].as_str().is_some_and(|text| text.starts_with("screen: firefight\n")));
        assert_eq!(got[1].1, json!({"screen": "firefight"}));
    }

    /// An element added to a block is one batch with one move, alone, not
    /// a reload; undoing it is a second move of the source's elements, and
    /// the game's last answer is the `was` of the next.
    #[test]
    fn an_added_element_is_one_batch_with_a_move() {
        let (_t, game, mut app, mut play, _) = paired("fan-grow-own", true);
        app.session.set_allow_growth(true);
        app.tags.allow_growth = true;
        part_op(&mut app, BlockOp::Add);
        until(&mut play, &mut app, "the move's batch", |p, _| {
            game.calls("edit.batch").len() == 1 && p.edits.sent.is_none()
        });
        frames(&mut play, &mut app, 20);
        let calls = game.calls("edit.batch");
        assert_eq!(calls.len(), 1);
        assert_eq!(calls[0]["writes"].as_array().unwrap().len(), 0);
        let moves = calls[0]["moves"].as_array().unwrap();
        assert_eq!(moves.len(), 1);
        assert_eq!(moves[0]["root"]["path"], "+0x8:bytes[8]");
        assert_eq!(
            (moves[0]["count"].clone(), moves[0]["stride"].clone()),
            (json!(3), json!(0xc))
        );
        assert_eq!(
            moves[0]["was"],
            json!({"count": 2, "address": tag_tests::PARTS})
        );
        let bytes = agent_proto::hot::decode_base64(moves[0]["bytes"].as_str().unwrap()).unwrap();
        assert_eq!(bytes.len(), 3 * 0xc);
        assert!(app.pairing.pending.iter().all(|r| r["doc"] != "tags"));
        assert!(game.calls(MAP_RELOAD).is_empty());

        app.dispatch(Action::Undo);
        until(&mut play, &mut app, "the undo's move", |p, _| {
            game.calls("edit.batch").len() == 2 && p.edits.sent.is_none()
        });
        let back = &game.calls("edit.batch")[1]["moves"][0];
        assert_eq!(back["count"], 2);
        assert_eq!(back["was"]["count"], 3);
        assert_ne!(back["was"]["address"], json!(tag_tests::PARTS));
        assert!(app.pairing.pending.iter().all(|r| r["doc"] != "tags"));
    }

    /// A block element removed is a Shape change: one play-copy reload in
    /// the own game, a Pending row of class `shape` in an attached one.
    #[test]
    fn a_shape_change_is_one_reload_or_one_pending_row() {
        let (_t, game, mut app, mut play, _) = paired("fan-shape-attached", false);
        remove_part(&mut app);
        until(&mut play, &mut app, "the layout row", |_, a| {
            a.pairing.pending.iter().any(|r| r["class"] == "shape")
        });
        frames(&mut play, &mut app, 20);
        assert!(game.calls(MAP_RELOAD).is_empty());
        assert_eq!(delivered(&app, View::Attached, Class::Shape), vec![Route::Pending]);

        let (_t, game, mut app, mut play, _) = paired("fan-shape-own", true);
        remove_part(&mut app);
        until(&mut play, &mut app, "the play-copy reload", |_, _| {
            game.calls(MAP_RELOAD).len() == 1
        });
        frames(&mut play, &mut app, 20);
        assert_eq!(game.calls(MAP_RELOAD).len(), 1);
        assert_eq!(delivered(&app, View::Game, Class::Shape), vec![Route::BuildLoad]);
    }
}
