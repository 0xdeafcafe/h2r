//! Placement proof walks on the disc. Reads choose a floor and verify the
//! result. The picker, World, toolbar and keys do all the editing.
use anyhow::{Context, Result, anyhow, ensure};
use dear_imgui_rs::{Key, MouseButton};
use scenario_edit::{
    BlockKind,
    geometry::{Gameplay, Ray, Vec3, add, dot, normalize, scale, sub},
    layers::LayerId,
};
use serde_json::{Value, json};

use super::{Step, Walk, picture::Rect, walk, world::point};
use crate::app::{App, Doc, package_doc};

mod camera;
mod creatures;
mod encounters;
mod forge;
mod library;
mod moving;
mod path;
mod volume;

const MP: &str = "coagulation";
const SCRATCH: &str = "scratch";

#[derive(Clone, Copy)]
struct Floor {
    eye: Vec3,
    centre: Vec3,
    at: [Vec3; 2],
}

impl Floor {
    fn find(app: &App, accepts: impl Fn(Vec3) -> bool) -> Result<Self> {
        let session = &app.session;
        let camera = session.camera();
        let near = |p| dot(sub(p, camera.target), sub(p, camera.target));
        let mut candidates: Vec<_> = session
            .world()
            .0
            .iter()
            .filter(|t| t.n[2] > 0.85)
            .map(|t| scale(add(add(t.p[0], t.p[1]), t.p[2]), 1. / 3.))
            .collect();
        candidates.sort_unstable_by(|&a, &b| near(a).total_cmp(&near(b)));
        for centre in candidates.into_iter().take(400) {
            let eye = add(centre, [0., -5., 5.]);
            let points = [-1.25, 1.25].map(|d| {
                let origin = add(centre, [d, d * 0.75, 0.45]);
                session.surface_hit(&Ray {
                    origin,
                    dir: [0., 0., -1.],
                })
            });
            let [Some(a), Some(b)] = points else { continue };
            let at = [a, b];
            let clear = |p: Vec3| {
                (p[2] - centre[2]).abs() < 0.3
                    && !session
                        .markers()
                        .iter()
                        .any(|m| dot(sub(m.position, p), sub(m.position, p)) < 2.)
                    && session
                        .surface_hit(&Ray {
                            origin: eye,
                            dir: normalize(sub(p, eye)),
                        })
                        .is_some_and(|q| close(p, q))
            };
            if clear(centre) && at.into_iter().all(|p| clear(p) && accepts(p)) {
                return Ok(Self { eye, centre, at });
            }
        }
        Err(anyhow!(
            "no visible pair of clear floor points near the opening camera"
        ))
    }

    fn look(self, w: &mut Walk<'_>) -> Result<()> {
        w.look(self.eye, self.centre)
    }
}

fn close(a: Vec3, b: Vec3) -> bool {
    let d = sub(a, b);
    dot(d, d) < 0.04
}

fn picture_bounds(w: &Walk<'_>, points: &[Vec3], pad: f32) -> Result<(Rect, Rect)> {
    let [l, t, r, b] = w.view()?;
    // The title and facts chip are part of the editor. Only sample World.
    let field = [l + 8., t + 44., r - 8., b - 64.];
    let mut edit = [r, b, l, t];
    for &p in points {
        let [x, y] = w.project(p)?;
        edit = [
            edit[0].min(x - pad),
            edit[1].min(y - pad),
            edit[2].max(x + pad),
            edit[3].max(y + pad),
        ];
    }
    Ok((field, edit))
}

fn aim(w: &mut Walk<'_>, p: Vec3) -> Result<()> {
    let target = point(w.project(p)?);
    w.h.aim(&target)?;
    w.input(Step::Wait(2))
}

fn surface_click(w: &mut Walk<'_>, p: Vec3) -> Result<()> {
    w.click(&point(w.project(p)?))
}

fn modified_key(w: &mut Walk<'_>, modifier: Key, key: Key) -> Result<()> {
    w.h.hold(modifier, true);
    let pressed = w.key(key);
    w.h.hold(modifier, false);
    pressed?;
    w.input(Step::Wait(2))
}

fn show_marks(w: &mut Walk<'_>, layer: LayerId, menu_index: usize) -> Result<()> {
    if !w.app.layers.marked(layer) {
        modified_key(w, Key::ModAlt, Key::V)?;
        w.click(&format!("###menu-show-often-{menu_index}"))?;
        // Show can stay open for several changes.
        if w.h.scene.find("###menu-show-often-0").is_ok() {
            w.key(Key::Escape)?;
        }
        ensure!(w.app.layers.marked(layer), "Show did not enable {layer:?}");
    }
    Ok(())
}

fn park(w: &mut Walk<'_>) -> Result<()> {
    w.h.aim("win:##studio-bar")?;
    w.settled()
}

fn clear_placement(w: &mut Walk<'_>, floor: Floor) -> Result<()> {
    aim(w, floor.centre)?;
    w.key(Key::Escape)?;
    ensure!(
        w.app.session.selected().is_none(),
        "Escape left the placement selected"
    );
    park(w)
}

fn save_level(w: &mut Walk<'_>, map: &str) -> Result<()> {
    w.shortcut(Key::S, false)?;
    let file = content::level_doc::file(map);
    let text = package_doc::item_file(
        &w.app.data_root(),
        SCRATCH,
        content::package::Kind::Level,
        &file,
    )
    .map_err(|why| anyhow!("{why}"))?
    .with_context(|| format!("Save did not write {file}: {:?}", w.app.status()))?;
    ensure!(
        !text.is_empty() && !w.app.doc_dirty(Doc::Map),
        "the level is still dirty"
    );
    Ok(())
}

fn hand_level(w: &Walk<'_>, map: &str, floor: Floor, validate: Value, expect: &str) -> Result<()> {
    let [x, y, z] = sub(floor.centre, floor.eye);
    let load = if validate["block"] == "netgame_flags" {
        json!({"scenario": map, "variant": "ctf"})
    } else {
        json!({"scenario": map})
    };
    w.hand_over(SCRATCH, json!({
        "level": map,
        "package": "packages/scratch",
        "expected": validate,
        "expect": expect,
        "launch": "Start h2 play with the same disc, --offline and --data pointing to this game folder. Start at the menu with an agent socket.",
        "verify": "Check packages.list includes scratch. Verify the gameplay level before inspecting it.",
        "calls": [
            ["packages.list", {}], ["game.load", load],
            ["session.wait", {"until": {"phase":"gameplay", "map_ticks":30}, "timeout_ms":120000}],
            ["render.view", {"eye":floor.eye, "yaw":y.atan2(x), "pitch":z.atan2(x.hypot(y)), "fov":60}],
            ["render.capture", {}], ["render.view", {"reset":true}]
        ]
    }))
}

struct Piece {
    block: BlockKind,
    /// An existing type for modeled objects, or a fresh gameplay marker.
    source: Option<usize>,
    query: String,
}

impl Piece {
    fn read(app: &App, block: BlockKind, query: &str, model: bool) -> Result<Self> {
        let s = app.session.scenario().context("missing level")?;
        if !model {
            return Ok(Self {
                block,
                source: None,
                query: query.into(),
            });
        }
        let mut blocks = vec![block];
        // Multiplayer levels put weapons and vehicles down as collections.
        let collections: &[&str] = match block {
            BlockKind::Weapons => &["rifle", "needler", "plasma_pistol", "shotgun", "smg", "magnum"],
            BlockKind::Vehicles => &["warthog", "ghost", "banshee", "scorpion", "wraith", "spectre"],
            _ => &[],
        };
        if !collections.is_empty() {
            blocks.push(BlockKind::NetgameEquipment);
        }
        for kind in blocks {
            let entry = (0..s.block(kind).len()).find_map(|i| {
                let tag = s.object_tag(kind, i)?;
                let leaf = s.tag_name(tag.id)?;
                let of_kind = collections.iter().any(|word| leaf.contains(word));
                (kind != BlockKind::NetgameEquipment || of_kind).then_some((i, leaf))
            });
            if let Some((i, leaf)) = entry {
                return Ok(Self {
                    block: kind,
                    source: Some(i),
                    query: leaf.to_owned(),
                });
            }
        }
        Err(anyhow!("no placed {block:?} with a named tag"))
    }

    fn add(&self, w: &mut Walk<'_>, at: Vec3, keyboard: bool) -> Result<()> {
        aim(w, at)?;
        if keyboard {
            modified_key(w, Key::ModShift, Key::A)?;
        } else {
            w.h.button(MouseButton::Middle, true);
            w.input(Step::Wait(2))?;
            w.h.button(MouseButton::Middle, false);
            w.input(Step::Wait(2))?;
            w.click("###pie-add")?;
        }
        w.click("##viewport-add-search")?;
        w.input(Step::Type(self.query.clone()))?;
        let base = format!("###add-{:?}", self.block);
        let id = self
            .source
            .map_or_else(|| base.clone(), |i| format!("{base}-{i}"));
        w.h.scene.find(&id)?;
        // The worker draws modeled placements asynchronously. A settled
        // frame from before the pick cannot show the newly placed model.
        let frame = self.source.and_then(|_| world_frame(&w.app));
        if keyboard {
            w.key(Key::Enter)?;
        } else {
            w.click(&id)?;
        }
        if let Some(frame) = frame {
            w.until("World frame after placing the object", |w| {
                world_frame(&w.app).is_some_and(|number| number > frame)
                    || w.app.pairing.level_view.failure().is_some()
            })?;
        }
        Ok(())
    }

    fn count(&self, app: &App) -> usize {
        app.session
            .scenario()
            .map_or(0, |s| s.block(self.block).len())
    }

    fn at(&self, app: &App, index: usize, want: Vec3) -> Result<()> {
        let s = app.session.scenario().context("missing level")?;
        let marker = app
            .session
            .markers()
            .iter()
            .find(|m| m.block == self.block && m.index == index)
            .context("missing placement marker")?;
        ensure!(
            close(marker.position, want),
            "{:?} {index} is at {:?}, expected {want:?}",
            self.block,
            marker.position
        );
        if let Some(from) = self.source {
            let old = s
                .object_tag(self.block, from)
                .context("missing source tag")?
                .id;
            ensure!(
                marker.object == Some(old),
                "placed {:?} instead of {old:?}",
                marker.object
            );
            if s.block(self.block).def.object_type.is_some() {
                let entry = s
                    .block(self.block)
                    .entry(index)
                    .context("missing copied object")?;
                let id = &entry[0x28..0x2c];
                ensure!(
                    (0..self.count(app)).filter(|&i| i != index).all(|i| s
                        .block(self.block)
                        .entry(i)
                        .is_some_and(|e| &e[0x28..0x2c] != id)),
                    "the copied placement reused an object ID"
                );
                ensure!(
                    entry[2..4] == [255, 255],
                    "the copied placement kept the source's scenario name"
                );
            }
        } else if self.block == BlockKind::NetgameFlags {
            ensure!(
                !s.left_out_flags().contains(&index),
                "the game will leave the flag out"
            );
        }
        Ok(())
    }
}

fn world_frame(app: &App) -> Option<u64> {
    Some(app.pairing.level_view.picture()?.frame()?.number)
}

fn flag_type(app: &App, index: usize, expected: i64) -> Result<()> {
    let s = app.session.scenario().context("missing level")?;
    let marker = app
        .session
        .markers()
        .iter()
        .find(|m| m.block == BlockKind::NetgameFlags && m.index == index)
        .context("missing CTF marker")?;
    ensure!(
        Gameplay::of(Some(s), marker).flag_type == Some(expected),
        "wrong CTF marker type at {index}"
    );
    ensure!(
        !s.left_out_flags().contains(&index),
        "the game will leave CTF marker {index} out"
    );
    Ok(())
}

fn placed(
    name: &'static str,
    block: BlockKind,
    query: &str,
    marks: Option<(LayerId, usize)>,
    // About the size the piece is drawn at, so the picture round it is
    // held still and the piece is most of what may change.
    pad: f32,
    game_expect: &str,
) -> Result<()> {
    walk(name, |run| {
        let mut w = run.open()?;
        w.level(MP);
        let piece = Piece::read(&w.app, block, query, marks.is_none())?;
        let first = piece.count(&w.app);
        let floor = Floor::find(&w.app, |_| true)?;
        w.step("before", |w| {
            if let Some((layer, row)) = marks {
                show_marks(w, layer, row)?;
            }
            floor.look(w)?;
            surface_click(w, floor.centre)?;
            park(w)
        });
        let before = w.last.clone();
        w.step("mouse-place", |w| {
            piece.add(w, floor.at[0], false)?;
            ensure!(
                piece.count(&w.app) == first + 1,
                "mouse did not add one entry"
            );
            piece.at(&w.app, first, floor.at[0])?;
            clear_placement(w, floor)
        });
        w.step("mouse-picture", |w| {
            let (field, edit) = picture_bounds(w, &floor.at[..1], pad)?;
            w.compare(&before, field, edit, true)
        });
        let mouse = w.last.clone();
        w.step("keyboard-place", |w| {
            piece.add(w, floor.at[1], true)?;
            ensure!(
                piece.count(&w.app) == first + 2,
                "Return did not add one entry"
            );
            piece.at(&w.app, first + 1, floor.at[1])?;
            clear_placement(w, floor)
        });
        w.step("keyboard-picture", |w| {
            let (field, edit) = picture_bounds(w, &floor.at[1..], pad)?;
            w.compare(&mouse, field, edit, true)
        });
        w.step("undo", |w| {
            w.shortcut(Key::Z, false)?;
            ensure!(
                piece.count(&w.app) == first + 1,
                "Undo did not take away the second placement"
            );
            piece.at(&w.app, first, floor.at[0])?;
            park(w)
        });
        w.step("undo-picture", |w| {
            let (field, edit) = picture_bounds(w, &floor.at[1..], pad)?;
            w.compare(&mouse, field, edit, false)
        });
        w.step("redo", |w| {
            w.shortcut(Key::Z, true)?;
            ensure!(
                piece.count(&w.app) == first + 2,
                "Redo did not restore the second placement"
            );
            piece.at(&w.app, first + 1, floor.at[1])?;
            park(w)
        });
        if block == BlockKind::NetgameFlags {
            let flags = w.last.clone();
            w.step("set-return-goal", |w| {
                flag_type(&w.app, first, 0)?;
                flag_type(&w.app, first + 1, 0)?;
                surface_click(w, floor.at[1])?;
                ensure!(
                    w.app.session.selected() == Some((block, first + 1)),
                    "click did not pick the second CTF marker"
                );
                w.click("###placed-type")?;
                w.click("##placed-type-find")?;
                w.input(Step::Type("CTF flag return".into()))?;
                w.key(Key::Enter)?;
                flag_type(&w.app, first + 1, 1)?;
                clear_placement(w, floor)
            });
            w.step("goal-picture", |w| {
                let (field, edit) = picture_bounds(w, &floor.at[1..], pad)?;
                w.compare(&flags, field, edit, true)
            });
            w.step("undo-goal", |w| {
                w.shortcut(Key::Z, false)?;
                flag_type(&w.app, first + 1, 0)?;
                park(w)
            });
            w.step("redo-goal", |w| {
                w.shortcut(Key::Z, true)?;
                flag_type(&w.app, first + 1, 1)?;
                park(w)
            });
        }
        let edited = w.last.clone();
        w.step("save", |w| save_level(w, MP));
        drop(w);

        let mut w = run.open()?;
        w.level(MP);
        w.step("reopen", |w| {
            if let Some((layer, row)) = marks {
                show_marks(w, layer, row)?;
            }
            ensure!(
                piece.count(&w.app) == first + 2,
                "reopen lost the placements"
            );
            piece.at(&w.app, first, floor.at[0])?;
            piece.at(&w.app, first + 1, floor.at[1])?;
            if block == BlockKind::NetgameFlags {
                flag_type(&w.app, first, 0)?;
                flag_type(&w.app, first + 1, 1)?;
            }
            floor.look(w)?;
            park(w)
        });
        w.step("retained-picture", |w| {
            let (field, edit) = picture_bounds(w, &floor.at, pad)?;
            w.compare(&edited, field, edit, false)
        });
        w.step("game", |w| hand_level(w, MP, floor, json!({
            "block": piece.block.name(), "rows": [first, first + 1], "positions": floor.at, "tag": piece.query,
        }), game_expect));
        Ok(())
    })
}

#[test]
#[ignore = "needs disc/halo2.iso (or $H2_DISC) and level-view"]
fn place_scenery() -> Result<()> {
    placed(
        "place-scenery",
        BlockKind::Scenery,
        "",
        None,
        40.,
        "Find both scenery copies. Check their model and collision at the recorded positions.",
    )
}

#[test]
#[ignore = "needs disc/halo2.iso (or $H2_DISC) and level-view"]
fn place_weapon() -> Result<()> {
    placed(
        "place-weapon",
        BlockKind::Weapons,
        "",
        None,
        20.,
        "Pick up the placed weapons in the match and check that both use the recorded type.",
    )
}

#[test]
#[ignore = "needs disc/halo2.iso (or $H2_DISC) and level-view"]
fn place_vehicle() -> Result<()> {
    placed(
        "place-vehicle",
        BlockKind::Vehicles,
        "",
        None,
        140.,
        "Get into both vehicles and verify each one drives from its new position.",
    )
}

#[test]
#[ignore = "needs disc/halo2.iso (or $H2_DISC) and level-view"]
fn place_player_start() -> Result<()> {
    placed(
        "place-player-start",
        BlockKind::StartingLocations,
        "new spawn point",
        Some((LayerId::SpawnPoints, 0)),
        42.,
        "Check both spawn locations with the spawn overlay and confirm eligible players can spawn at them.",
    )
}

#[test]
#[ignore = "needs disc/halo2.iso (or $H2_DISC) and level-view"]
fn place_flag_goal() -> Result<()> {
    placed(
        "place-flag-goal",
        BlockKind::NetgameFlags,
        "new netgame flag",
        Some((LayerId::Flags, 1)),
        52.,
        "Load the level in CTF. Verify the new flag spawn is eligible and the new return goal scores for the appropriate team.",
    )
}
