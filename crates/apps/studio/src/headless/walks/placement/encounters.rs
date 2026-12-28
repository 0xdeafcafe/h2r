use anyhow::{Context, Result, ensure};
use dear_imgui_rs::Key;
use scenario_edit::{
    encounters::{self, Encounters, Target, audit},
    geometry::{Vec3, dot, sub},
};
use serde_json::json;

use super::{
    App, Floor, Walk, aim, close, hand_level, park, picture_bounds, save_level, surface_click, walk,
};
use crate::app::{Action, EncounterAction, encounters::Placing, world_tool::WorldTool};
use crate::script::Button;

const MAP: &str = "05a_deltaapproach";

fn read(app: &App) -> Result<&Encounters> {
    let state = app.session.encounters().context("missing encounters")?;
    ensure!(
        state.error.is_none(),
        "encounters did not open: {:?}",
        state.error
    );
    Ok(&state.now)
}

fn squad_tool(w: &mut Walk<'_>, keyboard: bool) -> Result<()> {
    if w.app.world_tool() != WorldTool::Squad {
        if keyboard {
            w.key(Key::N)?;
        } else {
            w.click("strip-world>##squad")?;
        }
    }
    ensure!(
        w.app.world_tool() == WorldTool::Squad,
        "did not take the Squad tool"
    );
    w.input(super::Step::Wait(3))
}

fn clear(w: &mut Walk<'_>, floor: Floor) -> Result<()> {
    if w.app.desk().encounter_selected().is_some() {
        aim(w, floor.centre)?;
        w.key(Key::Escape)?;
    }
    ensure!(
        w.app.desk().encounter_selected().is_none(),
        "Escape left an encounter selected"
    );
    park(w)
}

fn here(app: &App, at: Vec3) -> Option<usize> {
    app.session
        .collision()?
        .locate(at, app.session.current_bsp())
        .map(|hit| hit.bsp)
}

fn quiet(app: &App, at: Vec3) -> bool {
    let Ok(e) = read(app) else { return false };
    let close_to = |p| dot(sub(p, at), sub(p, at)) < 1.;
    !e.squads
        .iter()
        .flat_map(|q| &q.starts)
        .any(|p| close_to(encounters::start_position(p)))
        && !e
            .zones
            .iter()
            .flat_map(|z| &z.positions)
            .any(|p| close_to(encounters::position_at(p)))
}

fn member(app: &App, squad: usize, first: usize, at: Vec3) -> Result<Vec3> {
    let e = read(app)?;
    let q = e.squads.get(squad).context("missing new squad")?;
    let raw = q.starts.get(first).context("missing new squad member")?;
    let got = encounters::start_position(raw);
    ensure!(
        close(got, at),
        "squad {squad} member {first} is at {got:?}, expected {at:?}"
    );
    let bsp = here(app, got).context("no BSP at the squad member")?;
    ensure!(
        app.encounter_bsp(Target::Start(squad, first))
            .map(usize::from)
            == Some(bsp),
        "member uses the wrong BSP"
    );
    if let Ok(zone) = usize::try_from(q.zone())
        && let Some(fixed) = e.zones.get(zone).and_then(|z| audit::zone_bsp(&z.raw))
    {
        ensure!(
            fixed == bsp,
            "squad starts in a zone of BSP {fixed}, member is in BSP {bsp}"
        );
    }
    Ok(got)
}

#[test]
#[ignore = "needs disc/halo2.iso (or $H2_DISC) and level-view"]
fn place_squad_members() -> Result<()> {
    walk("squad-members", |run| {
        let mut w = run.open()?;
        w.level(MAP);
        let squad = read(&w.app)?.squads.len();
        // Both members on the ground of the structure in view: where two
        // overlap, a squad's zone is in one of them only.
        let view = w.app.session.current_bsp().context("no structure in view")?;
        let floor = Floor::find(&w.app, |p| quiet(&w.app, p) && here(&w.app, p) == Some(view))?;
        w.step("before", |w| {
            squad_tool(w, false)?;
            floor.look(w)?;
            clear(w, floor)
        });
        let before = w.last.clone();
        w.step("new-squad-and-member", |w| {
            if w.app.encounters.placing != Some(Placing::Squad) {
                w.click("tools-world>##squad-put-squad")?;
            }
            surface_click(w, floor.at[0])?;
            member(&w.app, squad, 0, floor.at[0])?;
            ensure!(
                w.app.encounters.placing == Some(Placing::Start),
                "a new squad did not arm more members"
            );
            w.click("tools-world>##squad-put-member")?;
            ensure!(w.app.encounters.placing.is_none(), "Member stayed armed");
            w.click("tools-world>##squad-put-member")?;
            ensure!(w.app.encounters.placing == Some(Placing::Start));
            surface_click(w, floor.at[1])?;
            member(&w.app, squad, 1, floor.at[1])?;
            let e = read(&w.app)?;
            ensure!(
                e.squads.len() == squad + 1 && e.squads[squad].starts.len() == 2,
                "second click did not extend the new squad"
            );
            clear(w, floor)
        });
        let facing = |app: &App| -> Result<f32> {
            let start = read(app)?.squads.get(squad).and_then(|q| q.starts.get(1)).context("missing second start")?;
            Ok(encounters::start_facing(start)[0])
        };
        let old = facing(&w.app)?;
        let degrees = if (old.to_degrees() - 116.0).abs() < 1.0 { 53.0_f32 } else { 116.0 };
        w.step("face-member", |w| {
            let first = read(&w.app)?.squads[squad].starts[0].clone();
            surface_click(w, floor.at[1])?;
            ensure!(w.app.desk().encounter_selected() == Some(Target::Start(squad, 1)));
            w.reveal("##squad-form", "##start-facing-press")?;
            w.click("##squad-form>##start-facing-press")?;
            w.input(super::Step::Type(degrees.to_string()))?;
            w.key(Key::Enter)?;
            w.input(super::Step::Wait(3))?;
            ensure!((facing(&w.app)? - degrees.to_radians()).abs() < 1e-5);
            w.shortcut(Key::Z, false)?;
            ensure!(facing(&w.app)? == old);
            w.shortcut(Key::Z, true)?;
            ensure!((facing(&w.app)? - degrees.to_radians()).abs() < 1e-5);
            ensure!(read(&w.app)?.squads[squad].starts[0] == first, "another member changed");
            member(&w.app, squad, 1, floor.at[1])?;
            clear(w, floor)
        });
        let edited = w.last.clone();
        w.step("member-picture", |w| {
            let (field, edit) = picture_bounds(w, &floor.at[..1], 24.)?;
            w.compare(&before, field, edit, true)
        });
        w.step("keyboard-delete", |w| {
            surface_click(w, floor.at[1])?;
            ensure!(
                w.app.desk().encounter_selected() == Some(Target::Start(squad, 1)),
                "click did not pick the second member"
            );
            w.key(Key::Delete)?;
            ensure!(
                read(&w.app)?.squads[squad].starts.len() == 1,
                "Delete did not remove the second member"
            );
            clear(w, floor)
        });
        w.step("undo", |w| {
            w.shortcut(Key::Z, false)?;
            member(&w.app, squad, 1, floor.at[1])?;
            clear(w, floor)
        });
        w.step("undo-picture", |w| {
            let (field, edit) = picture_bounds(w, &floor.at, 24.)?;
            w.compare(&edited, field, edit, false)
        });
        w.step("redo", |w| {
            w.shortcut(Key::Z, true)?;
            ensure!(
                read(&w.app)?.squads[squad].starts.len() == 1,
                "Redo did not remove the second member"
            );
            Ok(())
        });
        w.step("save", |w| {
            w.shortcut(Key::Z, false)?;
            member(&w.app, squad, 1, floor.at[1])?;
            save_level(w, MAP)
        });
        drop(w);

        let mut w = run.open()?;
        w.level(MAP);
        w.step("reopen", |w| {
            squad_tool(w, true)?;
            floor.look(w)?;
            member(&w.app, squad, 0, floor.at[0])?;
            member(&w.app, squad, 1, floor.at[1])?;
            ensure!((facing(&w.app)? - degrees.to_radians()).abs() < 1e-5);
            clear(w, floor)
        });
        w.step("retained-picture", |w| {
            let (field, edit) = picture_bounds(w, &floor.at, 24.)?;
            w.compare(&edited, field, edit, false)
        });
        w.step("game", |w| hand_level(w, MAP, floor, json!({
            "squad": squad, "name": read(&w.app)?.squads.get(squad).context("missing new squad")?.name(), "starts": floor.at,
        }), "Read sim.ai.squads to verify both authored starts. Check whether the campaign activates this squad and observe the actors in its BSP."));
        Ok(())
    })
}

fn firing_point(app: &App, zone: usize, want: Vec3) -> Result<(Vec3, usize, u32)> {
    let e = read(app)?;
    let raw = e
        .zones
        .get(zone)
        .and_then(|z| z.positions.first())
        .context("missing firing point")?;
    let got = encounters::position_at(raw);
    ensure!(
        close(got, want) && encounters::position_area(raw) == 0,
        "wrong firing point or area: {got:?}"
    );
    let bsp = here(app, got).context("no BSP at firing point")?;
    let on = app
        .session
        .pathfinding()
        .and_then(|nav| nav.locate(got, Some(bsp)))
        .context("no sector in the point's BSP")?;
    let saved = audit::stored_sector(raw).context("firing point has no stored sector")?;
    ensure!(
        saved as usize == on.sector,
        "stored sector {saved} differs from BSP {bsp} sector {}",
        on.sector
    );
    ensure!(
        app.encounter_bsp(Target::Position(zone, 0))
            .map(usize::from)
            == Some(bsp),
        "Studio assigned the firing point to another BSP"
    );
    Ok((got, bsp, saved))
}

#[test]
#[ignore = "needs disc/halo2.iso (or $H2_DISC) and level-view"]
fn bind_firing_position() -> Result<()> {
    walk("firing-position", |run| {
        let mut w = run.open()?;
        w.level(MAP);
        let zone = read(&w.app)?.zones.len();
        let floor = Floor::find(&w.app, |p| {
            quiet(&w.app, p)
                && here(&w.app, p)
                    .and_then(|bsp| w.app.session.pathfinding()?.locate(p, Some(bsp)))
                    .is_some_and(|on| on.floor)
        })?;
        let at = floor.at[0];
        w.step("before", |w| {
            squad_tool(w, true)?;
            floor.look(w)?;
            w.click("###squads-view-1")?;
            w.click("##squads-add-zone")?;
            let e = read(&w.app)?;
            ensure!(
                e.zones.len() == zone + 1 && e.zones[zone].areas.len() == 1,
                "Add zone did not create an area"
            );
            ensure!(
                w.app.encounters.placing == Some(Placing::Position),
                "new area did not arm firing points"
            );
            park(w)
        });
        let before = w.last.clone();
        w.step("place-and-bind", |w| {
            surface_click(w, at)?;
            firing_point(&w.app, zone, at)?;
            clear(w, floor)
        });
        let made = firing_point(&w.app, zone, at)?;
        let edited = w.last.clone();
        w.step("point-picture", |w| {
            let (field, edit) = picture_bounds(w, &[at], 22.)?;
            w.compare(&before, field, edit, true)
        });
        w.step("keyboard-delete", |w| {
            surface_click(w, at)?;
            ensure!(
                w.app.desk().encounter_selected() == Some(Target::Position(zone, 0)),
                "click did not pick the firing point"
            );
            w.key(Key::Delete)?;
            ensure!(
                read(&w.app)?.zones[zone].positions.is_empty(),
                "Delete did not remove the firing point"
            );
            park(w)
        });
        w.step("undo", |w| {
            w.shortcut(Key::Z, false)?;
            ensure!(
                firing_point(&w.app, zone, at)? == made,
                "Undo lost the binding"
            );
            park(w)
        });
        w.step("redo", |w| {
            w.shortcut(Key::Z, true)?;
            ensure!(
                read(&w.app)?.zones[zone].positions.is_empty(),
                "Redo did not remove the firing point"
            );
            Ok(())
        });
        w.step("save", |w| {
            w.shortcut(Key::Z, false)?;
            ensure!(
                firing_point(&w.app, zone, at)? == made,
                "second Undo lost the binding"
            );
            save_level(w, MAP)
        });
        drop(w);

        let mut w = run.open()?;
        w.level(MAP);
        w.step("reopen", |w| {
            squad_tool(w, true)?;
            floor.look(w)?;
            ensure!(
                firing_point(&w.app, zone, at)? == made,
                "reopen lost the BSP or sector binding"
            );
            clear(w, floor)
        });
        w.step("retained-picture", |w| {
            let (field, edit) = picture_bounds(w, &[at], 22.)?;
            w.compare(&edited, field, edit, false)
        });
        w.step("game", |w| hand_level(w, MAP, floor, json!({
            "zone": zone, "position": made.0, "bsp": made.1, "sector": made.2,
        }), "Inspect the point on the correct BSP. Assign a squad an order that uses this area and verify an actor can reach the point in play."));
        Ok(())
    })
}

/// The Squad tool on a campaign level with several BSPs: taking it arms
/// nothing over a pick, a press on a member's mark picks it, its BSP is the
/// one in view, and a double click inside an area picks that area.
#[test]
#[ignore = "needs disc/halo2.iso (or $H2_DISC) and level-view"]
fn pick_members_and_areas_in_their_bsp() -> Result<()> {
    const LEVEL: &str = "03a_oldmombasa";
    walk("squad-picks", |run| {
        let mut w = run.open()?;
        w.level(LEVEL);
        w.until("the level's collision", |w| w.app.bsps_told())?;
        // One member alone in its place, so that nothing covers its mark.
        let far = |app: &App, squad: usize, at: Vec3| {
            read(app).is_ok_and(|e| !e.squads.iter().enumerate().any(|(s, q)| {
                s != squad && q.starts.iter().any(|p| {
                    let by = sub(encounters::start_position(p), at);
                    dot(by, by) < 4.
                })
            }))
        };
        let squads: Vec<(usize, Vec3)> = read(&w.app)?.squads.iter().enumerate()
            .filter(|(_, q)| q.starts.len() == 1)
            .map(|(s, q)| (s, encounters::start_position(&q.starts[0])))
            .collect();
        let bsp_of = |app: &App, squad| app.encounter_bsp(Target::Squad(squad));
        let first = squads.iter().copied().find(|&(s, at)| far(&w.app, s, at) && bsp_of(&w.app, s).is_some())
            .context("no squad of one stands alone")?;
        let second = squads.iter().copied()
            .find(|&(s, at)| far(&w.app, s, at) && bsp_of(&w.app, s).is_some_and(|b| Some(b) != bsp_of(&w.app, first.0)))
            .context("no lone squad in another BSP")?;
        w.app.dispatch(Action::Encounter(EncounterAction::Select(Some(Target::Squad(first.0)))));
        w.step("tool", |w| {
            squad_tool(w, false)?;
            ensure!(w.app.encounters.placing.is_none(), "the tool armed {:?} over a pick", w.app.encounters.placing);
            Ok(())
        });
        w.step("press-members", |w| {
            for (squad, at) in [first, second] {
                w.app.dispatch(Action::Encounter(EncounterAction::Frame(Target::Squad(squad))));
                w.input(super::Step::Wait(5))?;
                ensure!(w.app.bsp_now() == bsp_of(&w.app, squad), "squad {squad} is shown in BSP {:?}", w.app.bsp_now());
                surface_click(w, at)?;
                ensure!(
                    w.app.desk().encounter_selected() == Some(Target::Start(squad, 0)),
                    "a press on the member picked {:?}", w.app.desk().encounter_selected()
                );
            }
            Ok(())
        });
        w.step("double-click-area", |w| {
            let e = read(&w.app)?;
            // An area with room in its middle: a firing point there would
            // take the press.
            let (zone, area, middle) = e.zones.iter().enumerate().find_map(|(z, zone)| {
                (0..zone.areas.len()).find_map(|a| {
                    let of: Vec<Vec3> = zone.positions.iter()
                        .filter(|p| encounters::position_area(p) == a as i16)
                        .map(|p| encounters::position_at(p)).collect();
                    if of.len() < 4 { return None }
                    let middle = [0, 1, 2].map(|i| of.iter().map(|p| p[i]).sum::<f32>() / of.len() as f32);
                    let clear = zone.positions.iter().all(|p| {
                        let by = sub(encounters::position_at(p), middle);
                        dot(by, by) > 2.25
                    });
                    clear.then_some((z, a, middle))
                })
            }).context("no area with room in its middle")?;
            w.app.dispatch(Action::Encounter(EncounterAction::Frame(Target::Area(zone, area))));
            w.app.dispatch(Action::Encounter(EncounterAction::Select(Some(Target::Zone(zone)))));
            w.input(super::Step::Wait(5))?;
            let at = super::point(w.project(middle)?);
            w.input(super::Step::Click(at, Button::Double))?;
            w.input(super::Step::Wait(3))?;
            let picked = w.app.desk().encounter_selected();
            ensure!(matches!(picked, Some(Target::Area(z, _)) if z == zone), "a double click in area {area} picked {picked:?}");
            Ok(())
        });
        Ok(())
    })
}
