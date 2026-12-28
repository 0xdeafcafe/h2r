//! The native motion editors, over retail content and a stand-in for a
//! Theater recording.

use std::{fs, sync::Arc};

use anyhow::{Context, Result, ensure};
use dear_imgui_rs::Key;
use map::{FourCC, TagId};
use serde_json::json;
use tags::anim_keys::Kind;

use super::{Button, Run, Step, Walk, picture::Rect, walk, world::point};
use crate::app::{
    App, Doc, films, lips, pose::Space,
    shell::{LinkPage, Page},
};
use ::workspace::cinematic::{Cinematic, Player};

const LOCKOUT: &str = "lockout";
const ANIM_MAP: &str = "coagulation";
const PACKAGE: &str = "scratch";
const GRAPH: &str = r"objects\vehicles\warthog\warthog";
const CLIP_PICTURE: &str = "###clip-picture";
const POSE_PICTURE: &str = "###rig-picture";
const LIPS_PICTURE: &str = "###lips-face";
const LIPS_MAP: &str = "05a_deltaapproach";
const SOUND: &str = r"sound\dialog\levels\05_deltatemple\cinematics\x05_0110_mir";
const CINE_MAP: &str = "08b_deltacontrol";
const CINE_RULER: &str = "##cine-ruler";
const FILM_FILE: &str = "studio-motion-proof.h2film";

fn open_small(run: &mut Run) -> Result<Walk<'_>> {
    let mut w = run.open()?;
    // The animation and audio pictures have their own renderers.
    w.app.pairing.level_view.enabled = false;
    w.app.session.build_scenes = false;
    w.app.audition.headless = true;
    Ok(w)
}

fn type_in(w: &mut Walk<'_>, field: &str, words: &str) -> Result<()> {
    w.click(field)?;
    w.input(Step::Type(words.into()))
}

/// Click a field of the toolbar, from behind the arrow when the bar has no
/// room for it.
fn on_bar(w: &mut Walk<'_>, field: &str, more: &str) -> Result<()> {
    if w.h.scene.find(field).is_err() {
        w.click(more)?;
    }
    w.click(field)
}

fn open_tag(w: &mut Walk<'_>, group: [u8; 4], path: &str) -> Result<TagId> {
    let tag = w
        .app
        .shown_tags()
        .tags()
        .iter()
        .find(|tag| tag.group == FourCC(group) && tag.name.eq_ignore_ascii_case(path))
        .context("tag missing on the selected level")?
        .id;
    let group = std::str::from_utf8(&group)?;
    let leaf = path.rsplit('\\').next().context("missing tag name")?;
    let level = w.app.session.map_name().context("no level")?;
    let search = format!("#group:{group} in:{level} {leaf}");
    w.shortcut(Key::K, false)?;
    w.input(Step::Type(search))?;
    let leaf = leaf.to_ascii_lowercase();
    let is_tag_row = |label: &str| label.contains("###command-pane-") && label.to_ascii_lowercase().starts_with(&leaf);
    w.until("tag search result", |w| w.h.scene.items.iter().any(|item| is_tag_row(&item.label)))?;
    let label = w.h.scene.items.iter().find(|item| is_tag_row(&item.label)).context("tag row")?.label.clone();
    w.input(Step::Click(label, Button::Left))?;
    w.until("tag in front", |w| w.app.visible_doc() == Some(Doc::Tag(tag)))?;
    Ok(tag)
}

fn bounds(w: &Walk<'_>, target: &str) -> Result<Rect> {
    Ok(w.h.scene.find(target)?.0)
}

fn part([l, t, r, b]: Rect, [x, y, x1, y1]: Rect) -> Rect {
    [l + x * (r - l), t + y * (b - t), l + x1 * (r - l), t + y1 * (b - t)]
}

fn at(w: &Walk<'_>, target: &str, x: f32, y: f32) -> Result<String> {
    let [l, t, ..] = part(bounds(w, target)?, [x, y, x, y]);
    Ok(point([l, t]))
}

fn rest_pointer(w: &mut Walk<'_>) -> Result<()> {
    w.h.aim("1,1")?;
    w.input(Step::Wait(2))
}

fn drag_number(w: &mut Walk<'_>, field: &str, dx: f32) -> Result<()> {
    let (_, [x, y]) = w.h.scene.find(field)?;
    w.input(Step::Move(point([x, y])))?;
    w.input(Step::Down)?;
    let moved = w.input(Step::Move(point([x + dx, y])));
    let released = w.input(Step::Up);
    moved.and(released)
}

fn typed_turn(w: &mut Walk<'_>, picture: &str) -> Result<()> {
    let cursor = at(w, picture, 0.78, 0.43)?;
    w.h.aim(&cursor)?;
    // The pointer is there before the button goes down, or the picture
    // slides by the whole way it came.
    w.input(Step::Wait(2))?;
    w.h.button(dear_imgui_rs::MouseButton::Middle, true);
    let focused = w.input(Step::Wait(1));
    w.h.button(dear_imgui_rs::MouseButton::Middle, false);
    focused?;
    w.input(Step::Wait(1))?;
    for key in [Key::R, Key::Z, Key::Key6, Key::Key0, Key::Enter] {
        w.key(key)?;
    }
    rest_pointer(w)
}

fn forearm<'a>(nodes: impl IntoIterator<Item = &'a anim_edit::Node>) -> Result<usize> {
    nodes
        .into_iter()
        .position(|node| {
            let Some(name) = &node.name else { return false };
            let name = name.to_ascii_lowercase();
            let parts: Vec<_> = name.split(|c: char| !c.is_ascii_alphanumeric()).collect();
            parts.contains(&"l") && parts.contains(&"forearm")
        })
        .context("no left forearm in the graph")
}

fn pick_arm(w: &mut Walk<'_>, editor: &str, arm: usize) -> Result<()> {
    pick_bone(w, editor, arm, "forearm")
}

fn pick_bone(w: &mut Walk<'_>, editor: &str, bone: usize, query: &str) -> Result<()> {
    type_in(w, &format!("pane-{editor}-bones>##bones-find"), query)?;
    w.click(&format!("##{editor}-bones>###{editor}-bone-{bone}"))
}

fn clip_doc(w: &mut Walk<'_>) -> Result<u64> {
    w.app.clip_showing().and_then(|clip| clip.doc).context("no editable clip is shown")
}

fn clip_pose(w: &mut Walk<'_>, arm: usize) -> Result<Option<[f32; 4]>> {
    let doc = clip_doc(w)?;
    Ok(w.app.anim_doc(doc).map_err(anyhow::Error::msg)?.value_at(arm, Kind::Rotation, 0.0))
}

fn new_clip(w: &mut Walk<'_>) -> Result<()> {
    open_tag(w, *b"jmad", GRAPH)?;
    w.until("animation graph and clips", |w| w.app.clip_info().is_some() && w.h.scene.find(CLIP_PICTURE).is_ok())?;
    w.shortcut(Key::UpArrow, false)?;
    w.click("pane-clip-clips>##clips-new")?;
    w.click("screen-clip>##clip-start-pose")?;
    w.shortcut(Key::DownArrow, false)
}

#[test]
#[ignore = "needs a Halo 2 disc and a graphics adapter"]
fn animation_filters_also_plays_without_editing_the_graph() -> Result<()> {
    walk("motion-overlays", |run| {
        let mut w = open_small(run)?;
        w.level(ANIM_MAP);
        w.step("overlays", |w| {
            open_tag(w, *b"jmad", GRAPH)?;
            w.until("animation ready", |w| w.app.clip_graph_read().is_some() && w.h.scene.find("###clip-display-1").is_ok())?;
            w.click("###clip-display-1")?;
            let filter = "###clip-only-missing";
            w.until("Also plays filter", |w| w.h.scene.find(filter).is_ok())?;
            let before = w.app.clip_graph_read().context("no graph shown")?;
            let selected = w.app.anim.bench.clip;
            w.click(filter)?;
            ensure!(w.app.anim.bench.only_missing_overlays, "the mouse did not filter the overlay list");
            let mode = before.modes.first();
            let kind = mode.and_then(|m| m.classes.first()).and_then(|c| c.types.first()).context("no Warthog animation set")?;
            for (i, overlay) in kind.overlays.iter().enumerate() {
                if overlay.clip.local().is_some_and(|n| n < before.clips.len()) {
                    ensure!(w.h.scene.find(&format!("###clip-graph-overlay-{i}")).is_err(), "a local clip remained in the missing rows");
                }
            }
            w.click(filter)?;
            ensure!(!w.app.anim.bench.only_missing_overlays, "the filter stayed on");
            ensure!(w.app.anim.bench.clip == selected, "filtering selected another clip");
            ensure!(w.app.clip_graph_read().as_deref() == Some(before.as_ref()), "filtering edited the graph");
            w.click("pane-clip-clips>###clip-order-1")?;
            w.click("pane-clip-clips>###clip-order-0")?;
            w.click("pane-clip-clips>###clip-left-1")?;
            w.until("Bones beside Graph", |w| w.h.scene.find("pane-clip-bones>##bones-find").is_ok())?;
            ensure!(w.app.clip_graph_read().as_deref() == Some(before.as_ref()), "changing the view edited the graph");
            Ok(())
        });
        Ok(())
    })
}

#[test]
#[ignore = "needs a Halo 2 disc and a graphics adapter"]
fn animation_draws_a_transition_and_reopens_the_graph() -> Result<()> {
    use anim_edit::graph::{ClipRef, Set};

    struct Pair {
        tag: String,
        set: Set,
        choices: [usize; 3],
        nodes: [usize; 2],
        states: [String; 2],
    }

    let transition = |app: &App, tag, pair: &Pair| {
        let graph = app.anim_graph(tag).map_err(anyhow::Error::msg)?;
        let (_, kind) = graph.set(&pair.set).context("the edited animation set is missing")?;
        let clip = kind.transitions.iter().filter(|row| row.state == pair.states[0]).flat_map(|row| &row.to)
            .find(|way| way.mode == pair.set.mode && way.state == pair.states[1]).map(|way| way.clip);
        Ok::<_, anyhow::Error>(clip)
    };

    walk("motion-transition", |run| {
        let mut w = open_small(run)?;
        w.level(LIPS_MAP);
        let mut pair = None;
        w.step("draw-way", |w| {
            w.until("Delta Approach tags", |w| w.app.session.map_name() == Some(LIPS_MAP) && !w.app.shown_tags().tags().is_empty())?;
            'tags: for entry in w.app.shown_tags().tags().iter()
                .filter(|tag| tag.group == FourCC(*b"jmad") && tag.name.starts_with(r"objects\characters\")) {
                let Ok(graph) = w.app.anim_graph(entry.id) else { continue };
                if graph.clips.len() < 2 { continue }
                for (m, mode) in graph.modes.iter().enumerate() {
                    for (c, class) in mode.classes.iter().enumerate() {
                        for (k, kind) in class.types.iter().enumerate() {
                            let actions: Vec<_> = kind.actions.iter().take(4).enumerate()
                                .filter(|(_, action)| action.clip.local().is_some()).collect();
                            for &(i, from) in &actions {
                                for &(j, to) in &actions {
                                    if i == j || kind.transitions.iter().any(|row| row.state == from.name
                                        && row.to.iter().any(|way| way.mode == mode.name && way.state == to.name)) { continue }
                                    pair = Some(Pair {
                                        tag: entry.name.clone(), set: Set::new(&mode.name, &class.name, &kind.name),
                                        choices: [m, c, k], nodes: [i, j], states: [from.name.clone(), to.name.clone()],
                                    });
                                    break 'tags;
                                }
                            }
                        }
                    }
                }
            }
            let pair = pair.as_ref().context("no pair of local character actions to join")?;
            let tag = open_tag(w, *b"jmad", &pair.tag)?;
            w.until("animation ready", |w| w.app.clip_graph_read().is_some() && w.h.scene.find("###clip-display-1").is_ok())?;
            w.click("###clip-display-1")?;
            for ((field, i), name) in ["mode", "class", "type"].into_iter().zip(pair.choices)
                .zip([&pair.set.mode, &pair.set.class, &pair.set.kind]) {
                if i == 0 { continue }
                let field = format!("clip-graph-{field}");
                w.click(&format!("###{field}"))?;
                let row = format!("###{field}-{i}");
                if w.h.scene.find(&row).is_err() {
                    w.input(Step::Type(name.clone()))?;
                }
                w.click(&row)?;
            }
            let from = format!("##clip-graph-out-{}-0", pair.nodes[0]);
            let to = format!("##clip-graph-in-{}-0", pair.nodes[1]);
            w.until("transition dots", |w| w.h.scene.find(&from).is_ok() && w.h.scene.find(&to).is_ok())?;
            w.input(Step::Move(from))?;
            w.input(Step::Down)?;
            let moved = w.input(Step::Move(to));
            let released = w.input(Step::Up);
            moved.and(released)?;
            ensure!(transition(&w.app, tag, pair)?.is_none(), "drag wrote a transition before a clip was picked");
            let before = w.app.anim_graph(tag).map_err(anyhow::Error::msg)?;
            w.until("transition clip field", |w| w.h.scene.find("###clip-route-name").is_ok())?;
            w.click("###clip-route-name")?;
            w.click("###clip-route-name-0")?;
            ensure!(transition(&w.app, tag, pair)? == Some(ClipRef::own(0)), "the chosen clip did not join the states");
            let after = w.app.anim_graph(tag).map_err(anyhow::Error::msg)?;
            ensure!(before.clips == after.clips, "assigning a route edited a clip");
            // The way just made is the one shown: what it waits for is one edit.
            let link = |w: &Walk<'_>| -> Result<Option<u8>> {
                let graph = w.app.anim_graph(tag).map_err(anyhow::Error::msg)?;
                let (_, kind) = graph.set(&pair.set).context("the edited animation set is missing")?;
                Ok(kind.transitions.iter().filter(|row| row.state == pair.states[0]).flat_map(|row| &row.to)
                    .find(|way| way.mode == pair.set.mode && way.state == pair.states[1]).map(|way| way.link))
            };
            w.until("what the way waits for", |w| w.h.scene.find("###clip-route-waits").is_ok())?;
            w.click("###clip-route-waits")?;
            w.click("###clip-route-waits-2")?;
            ensure!(link(w)? == Some(2), "Waits for did not tie the way to change point B");
            w.shortcut(Key::Z, false)?;
            ensure!(link(w)? == Some(0), "Undo did not let the way go at any time");
            for off in ["###clip-graph-joins-at-field", "###clip-graph-joins-on-field"] {
                w.h.scene.find(off)?;
            }
            w.shortcut(Key::Z, false)?;
            ensure!(w.app.anim_graph(tag).map_err(anyhow::Error::msg)? == before, "Undo did not take back the whole route");
            w.shortcut(Key::Z, true)?;
            ensure!(w.app.anim_graph(tag).map_err(anyhow::Error::msg)? == after, "Redo did not recover the route");
            w.shortcut(Key::S, false)
        });
        drop(w);

        let mut w = open_small(run)?;
        w.level(LIPS_MAP);
        w.step("reopened", |w| {
            let pair = pair.as_ref().context("no transition was drawn")?;
            let tag = open_tag(w, *b"jmad", &pair.tag)?;
            ensure!(transition(&w.app, tag, pair)? == Some(ClipRef::own(0)), "the transition did not reopen");
            Ok(())
        });
        Ok(())
    })
}

#[test]
#[ignore = "needs a Halo 2 disc and a graphics adapter"]
fn animation_folds_seats_cover_and_the_ways_he_runs() -> Result<()> {
    walk("motion-groups", |run| {
        let mut w = open_small(run)?;
        w.level(LIPS_MAP);
        w.step("seats-and-cover", |w| {
            w.until("Delta Approach tags", |w| w.app.session.map_name() == Some(LIPS_MAP) && !w.app.shown_tags().tags().is_empty())?;
            let vehicles = w.app.shown_tags().tags().iter().filter(|tag| tag.group == FourCC(*b"vehi")).map(|tag| tag.id);
            let seats = crate::app::props::seat_roles(w.app.shown_tags(), vehicles, "label");
            let graphs: Vec<_> = w.app.shown_tags().tags().iter()
                .filter(|tag| tag.group == FourCC(*b"jmad") && tag.name.starts_with(r"objects\characters\"))
                .map(|tag| (tag.id, tag.name.clone())).collect();
            // One who both rides and takes cover, and runs more ways than one.
            let (name, first) = graphs.into_iter().find_map(|(id, name)| {
                let graph = w.app.anim_graph(id).ok()?;
                let runs = graph.modes.first()?.classes.first()?.types.first()?.actions.iter().filter(|a| a.name.starts_with("move_")).count();
                let modes: std::collections::BTreeSet<&str> = graph.clips.iter().filter_map(|clip| clip.name.split_once(':')).map(|(mode, _)| mode).collect();
                let seat = modes.iter().find(|mode| seats.contains_key(**mode))?;
                let cover = modes.iter().find(|mode| !seats.contains_key(**mode) && (mode.starts_with("corner_") || mode.starts_with("bunker_")))?;
                (runs > 1).then(|| (name, [seat.to_string(), cover.to_string()]))
            }).context("no character of the level rides, takes cover and runs")?;
            open_tag(w, *b"jmad", &name)?;
            w.until("animation ready", |w| w.app.clip_graph_read().is_some() && w.h.scene.find("###clip-display-1").is_ok())?;
            let before = w.app.clip_graph_read().context("no graph shown")?;
            let pane = "pane-clip-clips";
            for (key, mode) in ["in-a-seat", "behind-cover"].into_iter().zip(first) {
                let (row, mode) = (format!("{pane}>###clips-{key}"), format!("{pane}>###clips-mode-{mode}"));
                // Only the rows in sight are drawn: down the list to the
                // group's first mode, which its own row is just above.
                for _ in 0..400 {
                    if w.h.scene.find(&mode).is_ok() { break }
                    w.h.aim(&format!("win:{pane}"))?;
                    w.input(Step::Wheel(-3.0))?;
                    w.input(Step::Wait(1))?;
                }
                w.h.scene.find(&mode).context(key)?;
                w.click(&row)?;
                ensure!(w.h.scene.find(&mode).is_err(), "folding {key} left its modes listed");
                w.click(&row)?;
                ensure!(w.h.scene.find(&mode).is_ok(), "opening {key} did not list its modes again");
            }
            ensure!(w.app.clip_graph_read().as_deref() == Some(before.as_ref()), "folding a group edited the graph");
            Ok(())
        });
        w.step("ways-he-runs", |w| {
            let before = w.app.clip_graph_read().context("no graph shown")?;
            w.click("###clip-display-1")?;
            let (group, folded) = ("###clip-graph-group-0", format!("###clip-graph-node-{}", u32::MAX));
            w.until("the ways he runs, together", |w| w.h.scene.find(group).is_ok())?;
            w.input(Step::Click(group.into(), Button::Double))?;
            w.until("one node for the ways he runs", |w| w.h.scene.find(&folded).is_ok() && w.h.scene.find(group).is_err())?;
            w.input(Step::Click(folded.clone(), Button::Double))?;
            w.until("the ways he runs, apart", |w| w.h.scene.find(group).is_ok() && w.h.scene.find(&folded).is_err())?;
            ensure!(w.app.clip_graph_read().as_deref() == Some(before.as_ref()), "folding the ways he runs edited the graph");
            w.words("", "%");
            Ok(())
        });
        Ok(())
    })
}

#[test]
#[ignore = "needs a Halo 2 disc and a graphics adapter"]
fn pose_shuts_both_eyes_and_raises_both_brows() -> Result<()> {
    walk("motion-pose-face", |run| {
        let mut w = open_small(run)?;
        w.level(LIPS_MAP);
        w.step("blink-and-brows", |w| {
            pose_page(w)?;
            // Master Chief has no face: the first of the level who can blink.
            let rows = w.app.pose_characters().map_err(anyhow::Error::msg)?;
            let blinks = rows.iter().any(|row| w.app.pose_open(row.object).is_ok()
                && matches!(w.app.pose_blink(), Ok(Some(_))) && w.app.pose_brows().is_ok_and(|brows| brows.len() > 1));
            ensure!(blinks, "nobody on the level has eyelids and brows");
            let (pane, lids, brow) = ("pane-rig-properties", "##rig-blinks-field", "##rig-brow-brows");
            w.until("his eyelids", |w| w.h.scene.find(&format!("{pane}>{lids}")).is_ok())?;
            let shut = |w: &Walk<'_>| Ok::<_, anyhow::Error>(w.app.pose_blink().map_err(anyhow::Error::msg)?.unwrap_or_default());
            let open = shut(w)?;
            w.reveal(pane, lids)?;
            w.click(&at(w, lids, 0.8, 0.5)?)?;
            ensure!(shut(w)? > 0.5, "Blinks did not shut his eyes");
            w.shortcut(Key::Z, false)?;
            ensure!((shut(w)? - open).abs() < 1e-3, "Undo left his eyes shut");
            w.reveal(pane, brow)?;
            w.click(&at(w, brow, 0.9, 0.5)?)?;
            let brows = w.app.pose_brows().map_err(anyhow::Error::msg)?;
            ensure!(brows.iter().all(|(_, raised)| *raised > 0.3), "Brows did not raise every end of both brows");
            w.shortcut(Key::Z, false)?;
            let brows = w.app.pose_brows().map_err(anyhow::Error::msg)?;
            ensure!(brows.iter().all(|(_, raised)| raised.abs() < 1e-3), "Undo left the brows up");
            rest_pointer(w)
        });
        Ok(())
    })
}

#[test]
#[ignore = "needs a Halo 2 disc and a graphics adapter"]
fn clip_playback_choice_undoes_and_reopens() -> Result<()> {
    let playback = |w: &mut Walk<'_>| w.app.clip_showing().map(|s| s.summary.kind);
    walk("motion-clip-playback", |run| {
        let mut w = open_small(run)?;
        w.level(ANIM_MAP);
        w.step("choose-playback", |w| {
            new_clip(w)?;
            let field = "###clip-plays-field";
            w.reveal("##clip-side", field)?;
            let doc = clip_doc(w)?;
            w.click(field)?;
            w.click("###clip-plays-field-1")?;
            ensure!(playback(w) == Some("overlay"), "the playback choice did not change");
            ensure!(w.app.anim_doc(doc).map_err(anyhow::Error::msg)?.channels().next().is_none(), "the playback choice added keys");
            w.shortcut(Key::Z, false)?;
            ensure!(playback(w) == Some("base"), "Undo did not put Whole body back");
            w.shortcut(Key::Z, true)?;
            ensure!(playback(w) == Some("overlay"), "Redo did not restore On top of the rest");
            Ok(())
        });
        w.step("names-in-use", |w| {
            let doc = clip_doc(w)?;
            let names = w.app.clip_graph_read().context("no graph")?.names(true);
            for (field, all) in [("###clip-doing-field-names", &names.modes), ("###clip-with-field-names", &names.classes)] {
                let (n, named) = all.iter().enumerate().find(|(_, name)| *name != "any").context("the graph has no names to pick")?;
                w.reveal("##clip-side", field)?;
                w.click(field)?;
                w.click(&format!("{field}-{n}"))?;
                let place = w.app.clip_placement(doc);
                ensure!([&place.mode, &place.class].contains(&named), "{named:?} was picked and is not where the clip plays");
                w.shortcut(Key::Z, false)?;
            }
            let place = w.app.clip_placement(doc);
            ensure!([place.mode.as_str(), place.class.as_str()] == ["any"; 2], "Undo left {place:?}");
            Ok(())
        });
        w.step("save-playback", |w| {
            let when = "##clip-when-field";
            w.reveal("##clip-side", when)?;
            type_in(w, when, "walkproof_overlay")?;
            w.key(Key::Tab)?;
            w.shortcut(Key::S, false)?;
            let doc = clip_doc(w)?;
            ensure!(w.app.anim_doc_status(doc).map_err(anyhow::Error::msg)?.in_package(), "the overlay did not save");
            Ok(())
        });
        drop(w);

        let mut w = open_small(run)?;
        w.level(ANIM_MAP);
        w.step("reopen-playback", |w| {
            let tag = open_tag(w, *b"jmad", GRAPH)?;
            w.until("saved clip", |w| !w.app.anim_docs(tag).is_empty() && w.h.scene.find(CLIP_PICTURE).is_ok())?;
            w.shortcut(Key::UpArrow, false)?;
            let doc = w.app.anim_docs(tag).into_iter()
                .find(|&doc| w.app.clip_placement(doc).action == "walkproof_overlay")
                .context("the saved overlay did not reopen")?;
            w.click(&format!("###clip-new-{doc}"))?;
            ensure!(playback(w) == Some("overlay"), "the saved playback kind changed");
            Ok(())
        });
        Ok(())
    })
}

#[test]
#[ignore = "needs a Halo 2 disc and a graphics adapter"]
fn clip_holding_previews_a_weapon_without_editing_the_clip() -> Result<()> {
    const MARINE: &str = r"objects\characters\marine\marine";
    const RIFLE: &str = r"objects\weapons\rifle\battle_rifle\battle_rifle";
    walk("motion-clip-holding", |run| {
        let mut w = open_small(run)?;
        w.level(LIPS_MAP);
        w.step("open-clip", |w| {
            open_tag(w, *b"jmad", MARINE)?;
            w.until("clip picture", |w| w.h.scene.find(CLIP_PICTURE).is_ok())?;
            w.app.clip_hand_marker().map_err(anyhow::Error::msg)?;
            Ok(())
        });
        w.step("who-and-light", |w| {
            // Who wears it: another where the level has one, then him again.
            let users = w.app.clip_info().context("no clips")?.users.len();
            let was = w.app.anim.bench.model;
            if let Some(other) = (0..users).find(|&n| n != was) {
                for to in [other, was] {
                    on_bar(w, "###clip-on", "###clip-more")?;
                    w.click(&format!("###clip-on-{to}"))?;
                    ensure!(w.app.anim.bench.model == to, "On did not change who wears the clip");
                }
            }
            on_bar(w, "###clip-lit-from", "###clip-more")?;
            w.click("###clip-lit-from-0")?;
            ensure!(w.app.preview_light.picked.is_some(), "Lit from did not pick a light");
            Ok(())
        });
        w.step("hold-weapon", |w| {
            let doc = clip_doc(w)?;
            let revision = w.app.anim_doc(doc).map_err(anyhow::Error::msg)?.revision();
            let rifle = w.app.shown_tags().tags().iter()
                .find(|t| t.group.0 == *b"weap" && t.name == RIFLE)
                .context("the level has no battle rifle")?.id;
            on_bar(w, "###clip-holding", "###clip-more")?;
            w.input(Step::Type(RIFLE.to_owned()))?;
            w.key(Key::Enter)?;
            ensure!(w.app.anim.bench.weapon == Some(rifle), "the preview did not pick the rifle");
            ensure!(w.app.anim_doc(doc).map_err(anyhow::Error::msg)?.revision() == revision, "preview edited the clip");
            Ok(())
        });
        w.step("put-weapon-down", |w| {
            on_bar(w, "###clip-holding", "###clip-more")?;
            w.input(Step::Type("None".to_owned()))?;
            w.click("###clip-holding-0")?;
            ensure!(w.app.anim.bench.weapon.is_none(), "None left the weapon in his hand");
            Ok(())
        });
        Ok(())
    })
}

#[test]
#[ignore = "needs a Halo 2 disc and a graphics adapter"]
fn clip_takes_a_dropped_jma_and_reopens_the_keys() -> Result<()> {
    use std::fmt::Write as _;

    const NAME: &str = "walk-motion";
    let position = |w: &mut Walk<'_>, frame| -> Result<_> {
        let doc = clip_doc(w)?;
        Ok(w.app.anim_doc(doc).map_err(anyhow::Error::msg)?.value_at(0, Kind::Translation, frame))
    };
    walk("motion-clip-drop", |run| {
        let mut w = open_small(run)?;
        w.level(ANIM_MAP);
        w.step("drop-jma", |w| {
            new_clip(w)?;
            let before = clip_doc(w)?;
            let nodes = w.app.anim_doc(before).map_err(anyhow::Error::msg)?.nodes();
            let mut jma = format!("16394\n0\n2\n15\n1\nwalk\n{}\n", nodes.len());
            for node in nodes {
                let name = node.name.as_deref().context("the graph has an unnamed bone")?;
                writeln!(jma, "{name}\n{}", node.parent)?;
            }
            for root in [0, 100] {
                for n in 0..nodes.len() {
                    let x = if n == 0 { root } else { 0 };
                    writeln!(jma, "{x} 0 0\n0 0 0 1\n1")?;
                }
            }
            let file = w.run.dir.join(format!("{NAME}.jma"));
            fs::write(&file, jma)?;
            w.app.take_file(file);
            w.input(Step::Wait(3))?;
            let draft = clip_doc(w)?;
            ensure!(draft != before, "the drop left the blank clip in front");
            let clip = w.app.anim_doc(draft).map_err(anyhow::Error::msg)?;
            ensure!(clip.name() == NAME && clip.frames() == 3, "the 15 fps file did not become three 30 fps frames");
            ensure!(position(w, 1.0)? == Some([0.5, 0.0, 0.0, 0.0]), "the drop did not keep the resampled root translation");
            Ok(())
        });
        w.step("keep-import", |w| {
            let field = "##clip-when-field";
            w.reveal("##clip-side", field)?;
            type_in(w, field, "walkproof_jma")?;
            w.key(Key::Tab)?;
            w.shortcut(Key::S, false)?;
            let doc = clip_doc(w)?;
            ensure!(w.app.anim_doc_status(doc).map_err(anyhow::Error::msg)?.in_package(), "the JMA clip did not save");
            Ok(())
        });
        drop(w);

        let mut w = open_small(run)?;
        w.level(ANIM_MAP);
        w.step("reopen-import", |w| {
            let tag = open_tag(w, *b"jmad", GRAPH)?;
            w.until("saved clip", |w| !w.app.anim_docs(tag).is_empty() && w.h.scene.find(CLIP_PICTURE).is_ok())?;
            w.shortcut(Key::UpArrow, false)?;
            let doc = w.app.anim_docs(tag).into_iter()
                .find(|&doc| w.app.anim_doc_info(doc).is_ok_and(|info| info.name == NAME))
                .context("the imported clip did not reopen")?;
            w.click(&format!("###clip-new-{doc}"))?;
            ensure!(position(w, 1.0)? == Some([0.5, 0.0, 0.0, 0.0]), "the saved JMA key changed");
            Ok(())
        });
        Ok(())
    })
}

/// The Warthog's own graph has its body, its wheels and what they hang on;
/// the turret on it is another model.
#[test]
#[ignore = "needs a Halo 2 disc and a graphics adapter"]
fn animation_keys_a_wheel_and_reopens_the_clip() -> Result<()> {
    walk("motion-animation", |run| {
        let mut w = open_small(run)?;
        w.level(ANIM_MAP);
        let mut joint = None;
        w.step("clip", |w| {
            new_clip(w)?;
            let doc = clip_doc(w)?;
            let nodes = w.app.anim_doc(doc).map_err(anyhow::Error::msg)?.nodes();
            let query = "lf_suspension";
            let bone = nodes
                .iter()
                .position(|node| node.name.as_ref().is_some_and(|name| name.eq_ignore_ascii_case(query)))
                .context("no front left suspension in the Warthog graph")?;
            joint = Some((bone, query));
            w.shortcut(Key::Semicolon, false)?;
            w.input(Step::Type(query.into()))?;
            w.click(&format!("##clip-bones>###clip-bone-{bone}"))?;
            ensure!(w.app.anim.bench.lead == Some(bone), "the bone did not take the pick");
            rest_pointer(w)
        });
        let bone = || joint.map(|(bone, _)| bone).context("no suspension joint was picked");
        let before = w.last.clone();
        let mut dragged = None;
        w.step("mouse-turn", |w| {
            drag_number(w, "pane-clip-properties>##clip-turn-field-0", 105.)?;
            dragged = clip_pose(w, bone()?)?;
            ensure!(dragged.is_some(), "drag did not key the rotation");
            rest_pointer(w)
        });
        w.step("changed-picture", |w| {
            let field = bounds(w, CLIP_PICTURE)?;
            w.compare(&before, field, part(field, [0.12, 0.12, 0.88, 0.90]), true)
        });
        let mut keyed = None;
        w.step("keyboard-turn", |w| {
            typed_turn(w, CLIP_PICTURE)?;
            keyed = clip_pose(w, bone()?)?;
            ensure!(keyed.is_some() && keyed != dragged, "typed rotation did not add to the drag");
            let doc = clip_doc(w)?;
            let selected = bone()?;
            ensure!(
                w.app
                    .anim_doc(doc)
                    .map_err(anyhow::Error::msg)?
                    .channels()
                    .all(|(node, kind, _)| node == selected && kind == Kind::Rotation),
                "the turn keyed another channel"
            );
            Ok(())
        });
        w.step("undo-redo", |w| {
            w.shortcut(Key::Z, false)?;
            ensure!(clip_pose(w, bone()?)? == dragged, "Undo did not take back the typed turn");
            w.shortcut(Key::Z, true)?;
            ensure!(clip_pose(w, bone()?)? == keyed, "Redo did not restore the typed turn");
            Ok(())
        });
        w.step("save", |w| {
            let target = "##clip-when-field";
            w.reveal("##clip-side", target)?;
            type_in(w, target, "walkproof")?;
            w.key(Key::Tab)?;
            w.click("##bar-save")?;
            let doc = clip_doc(w)?;
            ensure!(
                w.app.anim_doc_status(doc).map_err(anyhow::Error::msg)?.in_package(),
                "the initial clip did not save: {:?}",
                w.app.status()
            );
            // A placement-only edit needs its own save and dirty indication.
            w.click(target)?;
            w.shortcut(Key::A, false)?;
            w.input(Step::Type("walkproof_final".into()))?;
            w.key(Key::Tab)?;
            ensure!(
                w.app.anim_doc_status(doc).map_err(anyhow::Error::msg)?.edited,
                "an action change was marked saved before writing"
            );
            w.shortcut(Key::S, false)?;
            ensure!(
                w.app.anim_doc_status(doc).map_err(anyhow::Error::msg)?.in_package(),
                "the action did not save: {:?}",
                w.app.status()
            );
            rest_pointer(w)
        });
        let finished = w.last.clone();
        drop(w);

        let mut w = open_small(run)?;
        w.level(ANIM_MAP);
        w.step("reopened", |w| {
            let tag = open_tag(w, *b"jmad", GRAPH)?;
            w.until("saved clip", |w| !w.app.anim_docs(tag).is_empty() && w.h.scene.find(CLIP_PICTURE).is_ok())?;
            w.shortcut(Key::UpArrow, false)?;
            let doc = w
                .app
                .anim_docs(tag)
                .into_iter()
                .find(|&doc| {
                    w.app.anim_doc(doc).is_ok_and(|clip| clip.name() == "new_clip")
                        && w.app.anim_doc_status(doc).is_ok_and(|status| status.in_package())
                })
                .context("the package's clip is missing")?;
            w.click(&format!("###clip-new-{doc}"))?;
            ensure!(w.app.clip_placement(doc).action == "walkproof_final", "the saved action did not return");
            let actual = clip_pose(w, bone()?)?.context("the saved rotation is missing")?;
            let expected = keyed.context("the typed rotation is missing")?;
            ensure!(
                actual.iter().zip(expected).all(|(a, b)| (a - b).abs() < 0.001),
                "saved rotation {actual:?}, expected {expected:?}"
            );
            w.shortcut(Key::DownArrow, false)?;
            let (bone, query) = joint.context("no suspension joint was picked")?;
            pick_bone(w, "clip", bone, query)?;
            rest_pointer(w)
        });
        w.step("retained-picture", |w| {
            let field = bounds(w, CLIP_PICTURE)?;
            w.compare(&finished, field, part(field, [0.12, 0.12, 0.88, 0.90]), false)
        });
        w.step("game", |w| w.hand_over(PACKAGE, json!({
            "level": ANIM_MAP, "graph": GRAPH, "action": "walkproof_final",
            "studio_call": ["game.preview", {"what": "animation", "target": format!("vehi:{GRAPH}"), "animation": "new_clip"}],
            "expect": "The package's animation plays with the saved turn in the Warthog's front left wheel.",
            "verify": "Build and load the package level. Run the Studio call and check game.result for the applied animation and captured wheel."
        })));
        Ok(())
    })
}

fn pose_page(w: &mut Walk<'_>) -> Result<()> {
    w.shortcut(Key::K, false)?;
    w.input(Step::Type(">Pose".into()))?;
    w.key(Key::Enter)?;
    w.until("Master Chief's pose picture", |w| {
        w.app.front_page() == Page::Link(LinkPage::Pose)
            && w.app.pose.character.as_ref().is_some_and(|c| c.name.contains("masterchief"))
            && w.h.scene.find(POSE_PICTURE).is_ok()
    })
}

#[test]
#[ignore = "needs a Halo 2 disc and a graphics adapter"]
fn pose_turns_a_forearm_and_reopens_the_preset() -> Result<()> {
    const NAME: &str = "Forearm rehearsal";
    let local = |app: &App, arm| Ok::<_, anyhow::Error>(app.pose_local(arm).map_err(anyhow::Error::msg)?.0);
    walk("motion-pose", |run| {
        let mut w = open_small(run)?;
        w.level(LOCKOUT);
        let mut arm = None;
        let mut initial = None;
        w.step("rig", |w| {
            pose_page(w)?;
            let bone = forearm(w.app.pose_nodes().map_err(anyhow::Error::msg)?)?;
            arm = Some(bone);
            w.shortcut(Key::Semicolon, false)?;
            w.input(Step::Type("forearm".to_owned()))?;
            w.click(&format!("##rig-bones>###rig-bone-{bone}"))?;
            ensure!(w.app.pose.selected == Some(bone), "Cmd+; did not focus the bones search");
            initial = Some(local(&w.app, bone)?);
            rest_pointer(w)
        });
        let bone = || arm.context("no pose forearm");
        let before = w.last.clone();
        let mut dragged = None;
        w.step("mouse-turn", |w| {
            drag_number(w, "pane-rig-properties>##rig-turn-by-field-0", 105.)?;
            dragged = Some(local(&w.app, bone()?)?);
            ensure!(dragged != initial, "the rotation did not move");
            rest_pointer(w)
        });
        w.step("changed-picture", |w| {
            let field = bounds(w, POSE_PICTURE)?;
            w.compare(&before, field, part(field, [0.12, 0.12, 0.88, 0.90]), true)
        });
        let mut keyed = None;
        w.step("keyboard-turn", |w| {
            typed_turn(w, POSE_PICTURE)?;
            keyed = Some(local(&w.app, bone()?)?);
            ensure!(keyed != dragged, "the typed rotation did not move");
            Ok(())
        });
        w.step("undo-redo", |w| {
            w.shortcut(Key::Z, false)?;
            ensure!(Some(local(&w.app, bone()?)?) == dragged, "Undo left the typed turn");
            w.shortcut(Key::Z, true)?;
            ensure!(Some(local(&w.app, bone()?)?) == keyed, "Redo lost the typed turn");
            Ok(())
        });
        w.step("bone-filters", |w| {
            let bone = bone()?;
            let other = w.app.pose_nodes().map_err(anyhow::Error::msg)?.iter().enumerate()
                .find(|(i, node)| *i != bone && node.name.as_ref().is_some_and(|n| n.contains("forearm")))
                .map(|(i, _)| i).context("no other forearm in the rig")?;
            let row = |i| format!("##rig-bones>###rig-bone-{i}");
            ensure!(w.h.scene.find(&row(other)).is_ok(), "All hid the other forearm");
            let change = w.app.pose_serial();
            for mode in [2, 1] {
                w.click(&format!("pane-rig-bones>###bones-shown-{mode}"))?;
                ensure!(w.h.scene.find(&row(bone)).is_ok(), "the filter hid the edited forearm");
                ensure!(w.h.scene.find(&row(other)).is_err(), "the filter kept an untouched forearm");
            }
            w.click("pane-rig-bones>###bones-shown-0")?;
            ensure!(w.h.scene.find(&row(other)).is_ok(), "All did not restore the other forearm");
            ensure!(w.app.pose_serial() == change, "filtering edited the pose");
            Ok(())
        });
        w.step("bones-over-him", |w| {
            const WORDS: &str = "H hides the bones";
            let [left, _, right, _] = bounds(w, POSE_PICTURE)?;
            if right - left >= crate::ui::kit::tokens::size::DIALOG_WIDTH {
                w.words("", WORDS);
            }
            w.click("pane-rig-bones>###bones-show")?;
            ensure!(w.app.pose.bones_hidden && !crate::probe::says("", WORDS), "the picture offers to hide bones that are hidden");
            w.click("pane-rig-bones>###bones-show")?;
            ensure!(!w.app.pose.bones_hidden, "the bones did not come back");
            Ok(())
        });
        w.step("hands-and-bend", |w| {
            let pane = "pane-rig-properties";
            let arm = bone()?;
            let turned = local(&w.app, arm)?;
            // The handles turn about the scene, then about the bone again.
            for (n, space) in [(1, Space::World), (0, Space::Local)] {
                on_bar(w, "###rig-about", "###rig-more")?;
                w.click(&format!("###rig-about-{n}"))?;
                ensure!(w.app.pose.space == space, "Turn about did not change the handles");
            }
            // The elbow, by its angle: one step, and Undo puts it back.
            w.reveal(pane, "##rig-bends-field")?;
            drag_number(w, &format!("{pane}>##rig-bends-field"), -20.0)?;
            ensure!(local(&w.app, arm)? != turned, "Bends to did not bend the elbow");
            w.shortcut(Key::Z, false)?;
            ensure!(local(&w.app, arm)? == turned, "Undo left the elbow bent");
            // A hand closes as one.
            for (field, left) in [("##rig-curl-left-field", true), ("##rig-curl-right-field", false)] {
                w.reveal(pane, field)?;
                drag_number(w, &format!("{pane}>{field}"), 30.0)?;
                let curled = w.app.pose_curl(left).map_err(anyhow::Error::msg)?;
                ensure!(curled > 0.05, "{field} closed the hand by {curled} only");
                let other = w.app.pose_curl(!left).map_err(anyhow::Error::msg)?;
                ensure!(other.abs() < 0.01, "{field} closed the other hand too");
                w.shortcut(Key::Z, false)?;
                ensure!(w.app.pose_fingers_rest(), "Undo left the fingers curled");
            }
            // The fingers of the game's own clips.
            let mut waited = 0;
            while !w.app.pose_grips().is_ok_and(|grips| !grips.is_empty()) {
                ensure!(waited < 1200, "his clips show no grip: {:?}", w.app.pose_grips().err());
                w.input(Step::Wait(2))?;
                waited += 1;
            }
            w.reveal(pane, "###rig-grips-field")?;
            w.click(&format!("{pane}>###rig-grips-field"))?;
            w.click("###rig-grips-field-1")?;
            w.until("the grip read", |w| !w.app.pose_fingers_rest())?;
            ensure!(local(&w.app, arm)? == turned, "a grip moved the arm");
            w.click(&format!("{pane}>###rig-grips-field"))?;
            w.click("###rig-grips-field-0")?;
            ensure!(w.app.pose_fingers_rest(), "None left the fingers in the grip");
            w.shortcut(Key::Z, false)?;
            w.shortcut(Key::Z, false)?;
            ensure!(w.app.pose_fingers_rest(), "Undo left the fingers in the grip");
            // A size is not a pose's to keep: the row says so and does nothing.
            let step = w.app.pose_serial();
            w.reveal(pane, "###rig-size-field")?;
            w.click(&format!("{pane}>###rig-size-field"))?;
            ensure!(w.app.pose_serial() == step, "Size changed the pose");
            rest_pointer(w)
        });
        w.step("properties-light", |w| {
            let pane = "pane-rig-properties";
            let cold = "###pose-light-cold";
            w.reveal(pane, cold)?;
            w.click(&format!("{pane}>{cold}"))?;
            ensure!(w.app.pose.light.name() == "Cold", "the Cold tile did not set the stage light");
            let cold = w.app.pose.light.rig;
            w.reveal(pane, "##pose-light-azimuth")?;
            drag_number(w, &format!("{pane}>##pose-light-azimuth"), 22.0)?;
            ensure!(w.app.pose.light.rig.key.yaw != cold.key.yaw, "the azimuth did not change");
            ensure!(w.app.pose.light.rig.key.pitch == cold.key.pitch, "adjusting azimuth changed elevation");
            w.reveal(pane, "###pose-light-soft_front")?;
            w.click(&format!("{pane}>###pose-light-soft_front"))?;
            ensure!(w.app.pose.light.name() == "Soft front", "the Soft tile did not restore its light");
            let noon = crate::app::stage_light::PRESETS.iter().position(|p| p.id == "noon").context("missing Noon light")?;
            w.click("tools-rig>###rig-lit-by")?;
            w.click(&format!("###rig-lit-by-{noon}"))?;
            ensure!(w.app.pose.light.name() == "Noon", "the toolbar did not change the stage light");
            Ok(())
        });
        w.step("look", |w| {
            let (looks, on) = w.app.pose_looks().map_err(anyhow::Error::msg)?;
            let step = w.app.pose_serial();
            // A model with the one look says so, and its field is off.
            let Some(other) = (0..looks.names.len()).find(|&n| n != on) else { return Ok(()) };
            for to in [other, on] {
                w.click("tools-rig>###rig-wears")?;
                w.click(&format!("###rig-wears-{to}"))?;
                ensure!(w.app.pose_looks().is_ok_and(|(_, on)| on == to), "Look did not put him in {}", looks.names[to]);
                w.until("him in the look", |w| w.h.scene.find(POSE_PICTURE).is_ok())?;
            }
            ensure!(w.app.pose_serial() == step, "a look edited the pose");
            Ok(())
        });
        w.step("beside-the-tag", |w| {
            for (tab, pane) in [(0, "pane-rig-changes"), (1, "pane-rig-used-by"), (3, "pane-rig-history")] {
                w.click(&format!("###rig-below-{tab}"))?;
                ensure!(w.h.scene.windows.iter().any(|win| win.name.contains(pane)), "{pane} is not under Properties");
            }
            // The other two benches keep the light on the bar, and Match has
            // its file and clip there.
            w.click("tools-rig>###rig-bench-2")?;
            for field in ["###rig-match-file", "###rig-match-clip"] {
                if w.h.scene.find(field).is_err() {
                    w.click("###rig-more")?;
                }
                w.h.scene.find(field)?;
            }
            w.key(Key::Escape)?;
            w.h.scene.find("tools-rig>###rig-lit-by")?;
            w.click("tools-rig>###rig-bench-0")
        });
        w.step("save-pose", |w| {
            w.click("##bar-save")?;
            type_in(w, "##poses-name", NAME)?;
            w.click("###poses-keep")?;
            let preset = w
                .app
                .pose_presets()
                .map_err(anyhow::Error::msg)?
                .iter()
                .find(|p| p.name == NAME)
                .context("pose was not saved")?;
            ensure!(
                preset.nodes.len() == 1 && preset.nodes[0].translation.is_none(),
                "posing changed more than one rotation"
            );
            w.words("##status-row", "1 saved pose");
            rest_pointer(w)
        });
        let finished = w.last.clone();
        drop(w);

        let mut w = open_small(run)?;
        w.level(LOCKOUT);
        w.step("reopened", |w| {
            pose_page(w)?;
            let target = format!("###pose-{NAME}");
            w.until("saved shelf row", |w| w.h.scene.find(&target).is_ok())?;
            w.click(&target)?;
            ensure!(Some(local(&w.app, bone()?)?) == keyed, "the preset did not put the saved turn back");
            pick_arm(w, "rig", bone()?)?;
            rest_pointer(w)
        });
        w.step("retained-picture", |w| {
            let field = bounds(w, POSE_PICTURE)?;
            w.compare(&finished, field, part(field, [0.12, 0.12, 0.88, 0.90]), false)
        });
        w.step("game", |w| {
            const CLIP: &str = "walkproof_pose";
            let graph = w.app.pose.character.as_ref().context("no character")?.graph;
            w.reveal("pane-rig-properties", "###rig-clip")?;
            w.click("###rig-clip")?;
            w.reveal("pane-rig-properties", "##rig-clip-name-field")?;
            type_in(w, "##rig-clip-name-field", CLIP)?;
            w.key(Key::Tab)?;
            w.reveal("pane-rig-properties", "###rig-clip-save")?;
            w.click("###rig-clip-save")?;
            ensure!(w.app.anim_docs(graph).iter().any(|&doc| {
                w.app.anim_doc(doc).is_ok_and(|clip| clip.name() == CLIP)
                    && w.app.anim_doc_status(doc).is_ok_and(|status| status.in_package())
            }), "the package did not get the pose's clip");
            w.hand_over(PACKAGE, json!({
                "level": LOCKOUT, "preset": NAME, "clip": CLIP,
                "verify": "Play this saved clip in a cinematic on Master Chief. Check the left forearm matches the Studio preset."
            }))
        });
        Ok(())
    })
}

fn lips_page(w: &mut Walk<'_>) -> Result<()> {
    let tag = open_tag(w, *b"snd!", SOUND)?;
    w.click("###sound-side-1")?;
    w.until("line, mouth and face", |w| {
        w.app.lips_sound() == Some(tag)
            && w.h.scene.find("##lips-open-field").is_ok()
            && w.h.scene.find(LIPS_PICTURE).is_ok()
    })?;
    let showing = mouth(w)?;
    ensure!(showing.why.is_none() && showing.ticks() > 5, "the line cannot be keyed: {:?}", showing.why);
    Ok(())
}

fn mouth(w: &mut Walk<'_>) -> Result<Arc<lips::Showing>> {
    match w.app.lips_front() {
        lips::Front::Here(showing) => Ok(showing),
        other => anyhow::bail!("no speech to edit: {other:?}"),
    }
}

#[test]
#[ignore = "needs a Halo 2 disc and a graphics adapter"]
fn lip_sync_keys_the_mouth_and_reopens_the_line() -> Result<()> {
    const OPEN: &str = "##lips-open-field";
    walk("motion-lips", |run| {
        let mut w = open_small(run)?;
        w.level(LIPS_MAP);
        let mut tick = None;
        let mut take = None;
        w.step("line", |w| {
            lips_page(w)?;
            let s = mouth(w)?;
            take = Some(s.take);
            // Set the playhead with the ruler, then make an audible syllable
            // open visibly farther without editing its audio.
            w.click(&at(w, "##lips-ruler", 0.43, 0.5)?)?;
            let at = lips::tick_at(w.app.lips.head);
            ensure!((1..s.ticks() - 1).contains(&at), "the ruler missed the body of the line: {at}");
            tick = Some(at);
            rest_pointer(w)
        });
        let before = w.last.clone();
        let mut mouse = None;
        w.step("mouse-key", |w| {
            let at = tick.context("no playhead tick")?;
            let old = mouth(w)?.curve[at];
            let across = if old < 128 { 0.91 } else { 0.07 };
            w.click(&self::at(w, OPEN, across, 0.5)?)?;
            let s = mouth(w)?;
            let now = s.curve[at];
            ensure!(
                old.abs_diff(now) > 40 && s.keys.iter().any(|key| key.tick == at),
                "slider did not key the mouth at {at}"
            );
            mouse = Some(s.curve.clone());
            rest_pointer(w)
        });
        w.step("changed-picture", |w| {
            let field = bounds(w, LIPS_PICTURE)?;
            w.compare(&before, field, part(field, [0.26, 0.38, 0.74, 0.86]), true)
        });
        let mut keyed = None;
        w.step("keyboard-key", |w| {
            let at = tick.context("no playhead tick")?;
            let was = mouse.as_ref().context("no mouse key")?[at];
            // A control takes Home and End once the keyboard is on it, and a
            // click alone leaves them to the page: Tab on, and back.
            w.key(Key::Tab)?;
            w.h.hold(Key::ModShift, true);
            let back = w.key(Key::Tab);
            w.h.hold(Key::ModShift, false);
            back?;
            w.input(Step::Wait(2))?;
            ensure!(lips::tick_at(w.app.lips.head) == at, "the slider lost the playhead");
            w.key(if was < 128 { Key::End } else { Key::Home })?;
            ensure!(lips::tick_at(w.app.lips.head) == at, "the inspector key moved the playhead");
            let s = mouth(w)?;
            ensure!(
                was.abs_diff(s.curve[at]) > 50 && s.keys.iter().any(|k| k.tick == at),
                "keyboard did not change the same mouth key"
            );
            keyed = Some(s.curve.clone());
            Ok(())
        });
        w.step("undo-redo", |w| {
            w.shortcut(Key::Z, false)?;
            ensure!(Some(mouth(w)?.curve.clone()) == mouse, "Undo lost the mouse edit");
            w.shortcut(Key::Z, true)?;
            ensure!(Some(mouth(w)?.curve.clone()) == keyed, "Redo lost the keyboard edit");
            Ok(())
        });
        w.step("save", |w| {
            w.shortcut(Key::S, false)?;
            let s = mouth(w)?;
            ensure!(
                !w.app.sound_mouth_is_edited(s.id, s.take.0, s.take.1),
                "mouth still unsaved: {:?}",
                w.app.status()
            );
            rest_pointer(w)
        });
        let finished = w.last.clone();
        drop(w);

        let mut w = open_small(run)?;
        w.level(LIPS_MAP);
        w.step("reopened", |w| {
            lips_page(w)?;
            let s = mouth(w)?;
            ensure!(
                Some(s.take) == take && Some(s.curve.clone()) == keyed,
                "the saved curve did not return for this take"
            );
            w.click(&at(w, "##lips-ruler", 0.43, 0.5)?)?;
            ensure!(Some(lips::tick_at(w.app.lips.head)) == tick, "the reopened picture is at a different tick");
            rest_pointer(w)
        });
        w.step("retained-picture", |w| {
            let field = bounds(w, LIPS_PICTURE)?;
            w.compare(&finished, field, part(field, [0.26, 0.38, 0.74, 0.86]), false)
        });
        w.step("game", |w| w.hand_over(PACKAGE, json!({
            "level": LIPS_MAP, "sound": SOUND, "take": take, "mouth_tick": tick,
            "verify": "Play the scene that says this line on the built package level. Check the actor's mouth during the line and listen for the original audio."
        })));
        Ok(())
    })
}

#[test]
#[ignore = "needs a Halo 2 disc and a graphics adapter"]
fn lip_sync_keys_the_brows_and_blinks_without_changing_the_mouth() -> Result<()> {
    use lips::FaceTrack::{Blinks, Brows};

    walk("motion-lips-face", |run| {
        let mut w = open_small(run)?;
        w.level(LIPS_MAP);
        let mut original = None;
        w.step("line", |w| {
            lips_page(w)?;
            w.click(&at(w, "##lips-ruler", 0.43, 0.5)?)?;
            original = Some(mouth(w)?);
            rest_pointer(w)
        });
        let before = w.last.clone();
        let mut brows = Vec::new();
        w.step("mouse-brows", |w| {
            let tick = lips::tick_at(w.app.lips.head);
            w.click(&at(w, "##lips-brows-field", 0.93, 0.5)?)?;
            let s = mouth(w)?;
            brows = s.sheet.face_keys(Brows).to_vec();
            ensure!(brows.len() == 1 && brows[0].tick == tick && brows[0].value > 0.75, "the brow field did not key the current tick");
            let original = original.as_ref().context("missing original mouth")?;
            ensure!(s.curve == original.curve && s.sheet.face_keys(Blinks).is_empty(), "the brow field edited another track");
            rest_pointer(w)
        });
        w.step("raised-brows", |w| {
            let field = bounds(w, LIPS_PICTURE)?;
            w.compare(&before, field, part(field, [0.26, 0.15, 0.74, 0.65]), true)
        });
        let mut blinks = Vec::new();
        w.step("keyboard-blinks", |w| {
            let tick = lips::tick_at(w.app.lips.head);
            w.click("###lips-track-7")?;
            w.key(Key::K)?;
            let s = mouth(w)?;
            blinks = s.sheet.face_keys(Blinks).to_vec();
            ensure!(blinks.len() == 1 && blinks[0].tick == tick, "K did not key the Blinks track at the playhead");
            w.click(&at(w, "##lips-blinks-field", 0.85, 0.5)?)?;
            let s = mouth(w)?;
            blinks = s.sheet.face_keys(Blinks).to_vec();
            ensure!(blinks.len() == 1 && blinks[0].value > 0.5, "the blink field did not update its key");
            ensure!(s.sheet.face_keys(Brows) == brows, "the blink field edited the brows");
            Ok(())
        });
        w.step("undo-redo-save", |w| {
            w.shortcut(Key::Z, false)?;
            ensure!(mouth(w)?.sheet.face_keys(Blinks).first().is_some_and(|key| key.value == 0.0), "Undo did not open the lids");
            w.shortcut(Key::Z, true)?;
            ensure!(mouth(w)?.sheet.face_keys(Blinks) == blinks, "Redo did not recover the blink");
            w.shortcut(Key::S, false)
        });
        drop(w);

        let mut w = open_small(run)?;
        w.level(LIPS_MAP);
        w.step("reopened", |w| {
            lips_page(w)?;
            let s = mouth(w)?;
            let original = original.as_ref().context("missing original mouth")?;
            ensure!(s.take == original.take && s.curve == original.curve, "the face edits changed the saved mouth");
            ensure!(s.sheet.face_keys(Brows) == brows && s.sheet.face_keys(Blinks) == blinks, "the facial keys did not reopen");
            w.click("pane-lips-lines>##lines-filter")?;
            w.click("###lines-filter-everyone")?;
            Ok(())
        });
        w.step("curves", |w| {
            w.click("###lips-sides-1")?;
            ensure!(w.app.lips.curves, "Curves did not open");
            ensure!(w.h.scene.find("##lips-high-6").is_ok(), "the brow curve is missing");
            w.click("###lips-sides-0")?;
            ensure!(!w.app.lips.curves, "Clips did not return");
            Ok(())
        });
        w.step("key-the-picked-track", |w| {
            w.click(&at(w, "##lips-ruler", 0.66, 0.5)?)?;
            let tick = lips::tick_at(w.app.lips.head);
            w.click("###lips-track-6")?;
            w.click("##lips-key")?;
            let s = mouth(w)?;
            let original = original.as_ref().context("missing original mouth")?;
            ensure!(s.sheet.face_keys(Brows).iter().any(|key| key.tick == tick), "the key button did not key the picked brows");
            ensure!(s.curve == original.curve && s.sheet.face_keys(Blinks) == blinks, "the key button changed another track");
            Ok(())
        });
        w.step("filter-and-paste-keys", |w| {
            let before = mouth(w)?;
            w.click("##lips-picked-tracks")?;
            ensure!(w.h.scene.find("###lips-track-6").is_ok(), "the filter hid the picked brow track");
            ensure!(w.h.scene.find("###lips-track-7").is_err(), "the filter left an unpicked track visible");
            w.click("##lips-picked-tracks")?;
            ensure!(w.h.scene.find("###lips-track-7").is_ok(), "the filter did not restore the blinks");
            w.click("##lips-copy-keys")?;
            w.click(&at(w, "##lips-ruler", 0.18, 0.5)?)?;
            let target = lips::tick_at(w.app.lips.head);
            w.click("##lips-paste-keys")?;
            let after = mouth(w)?;
            ensure!(
                after.sheet.face_keys(Brows).len() == before.sheet.face_keys(Brows).len() + 1
                    && after.sheet.face_keys(Brows).iter().any(|key| key.tick == target),
                "paste did not add the brow key at the playhead"
            );
            ensure!(after.curve == before.curve && after.sheet.face_keys(Blinks) == before.sheet.face_keys(Blinks), "paste changed an unrelated track");
            w.shortcut(Key::Z, false)?;
            ensure!(mouth(w)?.sheet.face_keys(Brows) == before.sheet.face_keys(Brows), "one Undo should take back the paste");
            w.shortcut(Key::Z, true)?;
            ensure!(mouth(w)?.sheet.face_keys(Brows) == after.sheet.face_keys(Brows), "Redo did not recover the pasted key");
            Ok(())
        });
        w.step("speed", |w| {
            w.click("###lips-speed")?;
            w.click("###lips-speed-1")?;
            ensure!(w.app.lips.speed == 0.5, "the line did not take half speed");
            w.click(&at(w, "##lips-ruler", 0.43, 0.5)?)?;
            let start = w.app.lips.head;
            w.click("##lips-play")?;
            w.until("line advancing at half speed", |w| w.app.lips_playing() && w.app.lips.head > start)?;
            w.click("##lips-play")?;
            ensure!(!w.app.lips_playing() && w.app.lips.head > start, "the line did not pause at its source time");
            Ok(())
        });
        Ok(())
    })
}

#[test]
#[ignore = "needs a Halo 2 disc and a graphics adapter"]
fn lip_sync_smooths_the_mouth_between_keys_and_reopens() -> Result<()> {
    use sound_edit::lipsync::{Between, Key as MouthKey};

    walk("motion-lips-between", |run| {
        let mut w = open_small(run)?;
        w.level(LIPS_MAP);
        let mut smooth = None;
        w.step("between-keys", |w| {
            lips_page(w)?;
            let keys = vec![MouthKey { tick: 0, value: 0.0 }, MouthKey { tick: 4, value: 1.0 }];
            w.app.lips_act(&lips::Act::Keys { keys: keys.clone() }).map_err(anyhow::Error::msg)?;
            w.settled()?;
            let before = mouth(w)?;
            const FIELD: &str = "###lips-between";
            w.reveal("##lips-side", FIELD)?;
            w.click(FIELD)?;
            w.click("###lips-between-1")?;
            let after = mouth(w)?;
            ensure!(after.sheet.between == Between::Smooth && after.keys == keys, "Smooth changed the key values");
            ensure!(after.curve[..5] == [0, 40, 128, 215, 255], "Smooth did not change the in-between mouth values");
            ensure!(after.sheet.words == before.sheet.words && after.wave == before.wave, "Smooth changed the line or its sound");
            smooth = Some(after.curve.clone());
            w.shortcut(Key::Z, false)?;
            let undone = mouth(w)?;
            ensure!(undone.curve == before.curve && undone.sheet.between == Between::Linear, "Undo did not restore straight lines");
            w.shortcut(Key::Z, true)?;
            let redone = mouth(w)?;
            ensure!(redone.curve == after.curve && redone.sheet.between == Between::Smooth, "Redo did not restore smooth joins");
            w.shortcut(Key::S, false)
        });
        drop(w);

        let mut w = open_small(run)?;
        w.level(LIPS_MAP);
        w.step("reopened", |w| {
            lips_page(w)?;
            let after = mouth(w)?;
            ensure!(Some(after.curve.clone()) == smooth && after.sheet.between == Between::Smooth, "the smooth curve did not reopen");
            Ok(())
        });
        Ok(())
    })
}

fn cine_page(w: &mut Walk<'_>) -> Result<()> {
    if w.app.front_page() != Page::Cinematics {
        w.shortcut(Key::K, false)?;
        w.input(Step::Type(">Cinematics".into()))?;
        w.key(Key::Enter)?;
    }
    w.until("cinematics", |w| {
        w.app.front_page() == Page::Cinematics && w.app.cinematics.rows.as_ref().is_some_and(|r| r.is_ok())
    })
}

fn cine_doc(app: &App) -> Result<&Cinematic> {
    let tool = &app.cinematics;
    tool.shown_authored().and_then(|i| tool.authored.docs.get(i)).context("no package cinematic in front")
}

fn titles(w: &Walk<'_>) -> Result<usize> {
    use ::workspace::cinematic::timeline::Kind;
    let doc = cine_doc(&w.app)?;
    let line = doc.to_timeline();
    Ok(crate::app::cinematics::line::clips(&line, Kind::Title).len())
}

fn picture_at(w: &mut Walk<'_>, across: f32) -> Result<()> {
    w.click(&at(w, CINE_RULER, across, 0.5)?)?;
    w.settled()?;
    rest_pointer(w)
}

fn title_area(w: &Walk<'_>) -> Result<(Rect, Rect)> {
    let field = w.view()?;
    Ok((field, part(field, [0.44, 0.78, 0.56, 0.88])))
}

#[test]
#[ignore = "needs a Halo 2 disc, graphics adapter and level-view"]
fn cinematic_follows_the_bsp_and_reopens_two_titles() -> Result<()> {
    const SCENE: &str = "c08_intra3_scene_03";
    walk("motion-cinematic", |run| {
        let mut w = run.open()?;
        w.level(CINE_MAP);
        w.step("bsp-follow", |w| {
            cine_page(w)?;
            type_in(w, "##cine-find", SCENE)?;
            w.click(&format!("###cine-row-scene-{SCENE}"))?;
            let first = w.app.cinematics.piece().and_then(|p| p.shots.first()).context("no shot in the disc scene")?;
            let index = first.index;
            let tick = first.start;
            // Keep the search from filtering away the shot rows.
            w.click("##cine-find")?;
            w.shortcut(Key::A, false)?;
            w.key(Key::Backspace)?;
            w.reveal("##cine-rows", &format!("###cine-row-shot-{index}"))?;
            w.click(&format!("###cine-row-shot-{index}"))?;
            ensure!(w.app.cinematics.playhead == tick, "the shot click did not move the playhead");
            w.settled()?;
            ensure!(
                w.app.bsp_now() == Some(3) && w.app.cinematics.shot_bsp.as_ref().is_some_and(|(index, _)| *index == 3),
                "the view did not follow the caller to BSP 3: {:?}",
                w.app.cinematics.shot_bsp
            );
            w.key(Key::End)?;
            ensure!(w.app.cinematics.playhead > tick, "End did not move the playhead");
            w.key(Key::Home)?;
            ensure!(
                w.app.cinematics.playhead == 0 && w.app.bsp_now() == Some(3),
                "Home did not restore the playhead and BSP"
            );
            Ok(())
        });
        let mut script = None;
        w.step("two-shots", |w| {
            cine_page(w)?;
            w.click("tools-cinematic>##cine-add")?;
            w.click("###menu-cine-add-new")?;
            w.click("screen-cinematic>##cine-start-two")?;
            script = Some(cine_doc(&w.app)?.script.clone());
            w.key(Key::Key1)?;
            w.settled()
        });
        w.step("mouse-title", |w| {
            w.key(Key::Home)?;
            w.click("tools-cinematic>##cine-add")?;
            w.click("###menu-cine-add-title")?;
            ensure!(titles(w)? == 1, "the Add menu did not create a title");
            picture_at(w, 0.77)
        });
        let before = w.last.clone();
        let mut second_view = None;
        w.step("keyboard-title", |w| {
            w.key(Key::PageUp)?;
            let second = w.app.cinematics.playhead;
            ensure!(second > 0, "Page Up did not find the second cut");
            w.key(Key::T)?;
            ensure!(titles(w)? == 2, "T did not add another title");
            picture_at(w, 0.77)?;
            let player = Player::new(cine_doc(&w.app)?).map_err(anyhow::Error::msg)?;
            ensure!(
                player.at(f64::from(w.app.cinematics.playhead)).titles.iter().any(|t| t.opacity > 0.),
                "the title is not in this frame"
            );
            second_view = Some(w.app.cinematics.playhead);
            Ok(())
        });
        w.step("changed-picture", |w| {
            let (field, edit) = title_area(w)?;
            w.compare(&before, field, edit, true)
        });
        w.step("undo-redo", |w| {
            w.shortcut(Key::Z, false)?;
            ensure!(titles(w)? == 1, "Undo did not take away the second title");
            w.shortcut(Key::Z, true)?;
            ensure!(titles(w)? == 2, "Redo did not restore the second title");
            picture_at(w, 0.77)
        });
        let finished = w.last.clone();
        let mut saved = None;
        w.step("save", |w| {
            w.shortcut(Key::S, false)?;
            let doc = cine_doc(&w.app)?;
            ensure!(!w.app.cinematics.authored.unsaved(doc), "the cinematic is still unsaved: {:?}", w.app.status());
            saved = Some(doc.clone());
            Ok(())
        });
        drop(w);

        let mut w = run.open()?;
        w.level(CINE_MAP);
        w.step("reopened", |w| {
            cine_page(w)?;
            let script = script.as_deref().context("no saved cinematic name")?;
            let picked = format!("###cine-row-scene-{script}");
            // With a cinematic shown, the level's own are folded away.
            if w.h.scene.find(&format!("##cine-rows>{picked}")).is_err() {
                w.click("##cine-rows>###cine-group-level")?;
            }
            w.reveal("##cine-rows", &picked)?;
            w.click(&picked)?;
            ensure!(Some(cine_doc(&w.app)?) == saved.as_ref(), "the saved cinematic changed when reopened");
            w.key(Key::Key1)?;
            picture_at(w, 0.77)?;
            ensure!(Some(w.app.cinematics.playhead) == second_view, "the reopened shot is at a different tick");
            Ok(())
        });
        w.step("retained-picture", |w| {
            let (field, edit) = title_area(w)?;
            w.compare(&finished, field, edit, false)
        });
        w.step("game", |w| w.hand_over(PACKAGE, json!({
            "level": CINE_MAP, "cinematic": script, "title_tick": second_view,
            "calls": [["cinematic.list", {}], ["cinematic.play", {"name": script}], ["render.capture", {}], ["cinematic.stop", {}]],
            "verify": "On the built package level, watch both titles in their shots. Scrub the disc scene from Studio with the game connected and check the rendered BSP follows to 3."
        })));
        Ok(())
    })
}

fn film_page(w: &mut Walk<'_>, path: &std::path::Path) -> Result<()> {
    w.shortcut(Key::K, false)?;
    w.input(Step::Type(">Captures".into()))?;
    w.key(Key::Enter)?;
    w.until("the isolated film in Captures", |w| {
        w.app.front_page() == Page::Link(LinkPage::Films) && w.app.films.film(path).is_some()
    })?;
    type_in(w, "##captures-find", FILM_FILE)?;
    w.input(Step::Click("captures-grid>##captures-item-0".into(), Button::Right))?;
    w.click("###menu-captures-film")?;
    w.until("film timeline", |w| w.h.scene.find("##captures-ruler").is_ok())?;
    ensure!(w.app.films.selected() == Some(&films::Key::File(path.to_owned())), "a different recording opened");
    Ok(())
}

fn film_ranges(w: &Walk<'_>, path: &std::path::Path) -> Vec<(u64, u64)> {
    w.app
        .films
        .clips
        .iter()
        .filter(|clip| clip.film_path.as_deref() == Some(path))
        .map(|clip| (clip.clip.from_tick, clip.clip.to_tick))
        .collect()
}

#[test]
#[ignore = "needs a Halo 2 disc and graphics adapter"]
fn theater_marks_two_clips_and_reopens_the_film() -> Result<()> {
    const RULER: &str = "##captures-ruler";
    walk("motion-theater", |run| {
        let root = run.data.path().join("data");
        let path = root.join("films").join(FILM_FILE);
        fs::create_dir_all(path.parent().context("film directory")?)?;
        // Ten minutes of nothing on Lockout: the editor marks times of it
        // and does not play it.
        films::tests::write_film(&path, LOCKOUT, 30 * 600);
        let read = films::read_film(&path, &root);
        ensure!(
            read.problem.is_none() && read.retired.is_none() && read.seconds() >= 4.,
            "need a playable film of at least four seconds: {:?}",
            read.problem.or(read.retired)
        );
        let mut w = open_small(run)?;
        w.step("film", |w| {
            ensure!(w.app.maps().contains(&read.map), "the disc does not contain the film's level {}", read.map);
            film_page(w, &path)?;
            rest_pointer(w)
        });
        let before = w.last.clone();
        let mut mouse = None;
        w.step("mouse-clip", |w| {
            w.click(&at(w, RULER, 0.16, 0.5)?)?;
            w.click("##captures-in")?;
            w.click(&at(w, RULER, 0.37, 0.5)?)?;
            w.click("##captures-out")?;
            w.click("##captures-save")?;
            let ranges = film_ranges(w, &path);
            ensure!(
                ranges.len() == 1 && ranges[0].0 > 0 && ranges[0].0 < ranges[0].1,
                "the mouse did not save an interior range: {ranges:?}"
            );
            mouse = Some(ranges[0]);
            rest_pointer(w)
        });
        w.step("changed-timeline", |w| {
            let [l, t, r, _] = bounds(w, RULER)?;
            let [x, _, end, foot] = bounds(w, "##captures-clip-0")?;
            w.compare(&before, [l, t, r, foot], [x, t, end + 4., foot], true)
        });
        let mut saved = Vec::new();
        w.step("keyboard-clip", |w| {
            // The ruler owns the transport keys after picking the film time.
            w.click(&at(w, RULER, 0.64, 0.5)?)?;
            for key in [Key::I, Key::Period, Key::Period, Key::O, Key::C] {
                w.key(key)?;
            }
            saved = film_ranges(w, &path);
            let first = mouse.context("no mouse clip")?;
            let next = saved.iter().find(|&&range| range != first).context("the keyboard did not save its range")?;
            ensure!(
                saved.len() == 2 && next.0 > first.1 && next.1 == next.0 + 2,
                "the keys did not mark two ticks: {saved:?}"
            );
            Ok(())
        });
        w.step("undo-redo", |w| {
            w.shortcut(Key::Z, false)?;
            ensure!(
                film_ranges(w, &path).first().copied() == mouse && film_ranges(w, &path).len() == 1,
                "Undo did not remove the second clip"
            );
            w.shortcut(Key::Z, true)?;
            ensure!(film_ranges(w, &path) == saved, "Redo did not restore the second clip");
            Ok(())
        });
        w.step("save-check", |w| {
            ensure!(films::clips_file(&root).is_file() && saved.len() == 2, "Theater's shared clip list did not save");
            w.click("##captures-start")?;
            rest_pointer(w)
        });
        let finished = w.last.clone();
        drop(w);

        let mut w = open_small(run)?;
        w.step("reopened", |w| {
            film_page(w, &path)?;
            ensure!(film_ranges(w, &path) == saved, "Theater's saved ranges did not reload");
            w.h.scene.find("##captures-clip-0")?;
            w.h.scene.find("##captures-clip-1")?;
            rest_pointer(w)
        });
        w.step("retained-timeline", |w| {
            let [l, t, r, _] = bounds(w, RULER)?;
            let [x, _, end, foot] = bounds(w, "##captures-clip-0")?;
            w.compare(&finished, [l, t, r, foot], [x, t, end.min(r), foot], false)?;
            Ok(())
        });
        w.step("game", |w| {
            let game = w.run.dir.join("game");
            fs::create_dir_all(game.join("films"))?;
            fs::copy(&path, game.join("films").join(FILM_FILE))?;
            fs::copy(films::clips_file(&root), films::clips_file(&game))?;
            fs::write(game.join("check.json"), serde_json::to_vec_pretty(&json!({
                "film": format!("films/{FILM_FILE}"), "level": read.map, "clips": saved,
                "calls": [["theater.state", {}], ["render.capture", {}]],
                "verify": "The film here is a stand-in with no play in it. Record ten minutes on this level and put that film in its place under the same name, then use this game data folder. Play the first clip from the Theater Clips tab. Check that it starts at the saved in point and pauses at the out point."
            }))?)?;
            Ok(())
        });
        Ok(())
    })
}
