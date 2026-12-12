//! The Physics panel's Simulation body (docs/apps/studio/physics-lab.md):
//! pause and one tick, the live bodies and projectiles, and the followed one's
//! timeline, state, contacts, speed and events. The state is
//! `app::physics_lab`'s; the calls are `play::physics_lab`'s, made only while
//! this draws.

use dear_imgui_rs::Ui;

use super::controls;
use crate::app::physics_lab::{Subject, frame_cursor, length};
use crate::app::{Action, App};
use crate::play::pair::Request;
use crate::play::step::Route;
use crate::theme;

/// Rows a list shows before it scrolls.
const ROWS: f32 = 7.0;

/// Draws the Simulation body. The caller owns the panel, its tabs and
/// `app.physics_lab.open`; the game is read only while this is drawn.
pub(super) fn draw(ui: &Ui, app: &mut App, _actions: &mut Vec<Action>) {
    app.physics_lab.wanted = true;
    app.physics_lab.drawn_frame = Some(ui.frame_count());
    clock(ui, app);
    if !app.physics_lab.live() {
        controls::note(ui, "Play a level to inspect its physics", None);
        return;
    }
    if let Some(note) = &app.physics_lab.note {
        controls::note(ui, note, Some(theme::WARN));
    }
    around(ui, app);
    list(ui, app);
    timeline(ui, app);
    followed(ui, app);
}

/// The scrubber over the kept samples: pin one, step, follow the latest, and
/// frame the shown one. The game's time does not move.
fn timeline(ui: &Ui, app: &mut App) {
    let lab = &app.physics_lab;
    let Some((at, sample)) = lab.cursor() else {
        return;
    };
    let (count, tick, following) = (lab.samples().len(), sample.tick, lab.following());
    theme::group_header(ui, "Timeline");
    let how = if following { "latest" } else { "pinned" };
    controls::note(
        ui,
        &format!("Sample {} of {count}, tick {tick}, {how}", at + 1),
        None,
    );
    let mut to = i32::try_from(at).unwrap_or(0);
    let last = i32::try_from(count - 1).unwrap_or(0);
    if last > 0 && ui.slider_i32("##physics-scrub", &mut to, 0, last) {
        app.physics_lab.pick(usize::try_from(to).unwrap_or(0));
    }
    let oldest = (at == 0).then_some("This is the oldest sample");
    if controls::action_off(ui, "Previous", "physics-previous", oldest) {
        app.physics_lab.pick_by(-1);
    }
    controls::same_line_if_fits(ui, "Next");
    let newest = (at + 1 == count).then_some("This is the newest sample");
    if controls::action_off(ui, "Next", "physics-next", newest) {
        app.physics_lab.pick_by(1);
    }
    controls::same_line_if_fits(ui, "Latest");
    let followed = following.then_some("Already following the latest");
    if controls::action_off(ui, "Latest", "physics-latest", followed) {
        app.physics_lab.latest();
    }
    controls::same_line_if_fits(ui, "Focus");
    let elsewhere = (app.physics_lab.map() != app.session.map_name())
        .then_some("Open the game's level in Studio to frame a sample");
    if controls::action_off(ui, "Focus", "physics-focus", elsewhere)
        && let Err(why) = frame_cursor(app)
    {
        app.physics_lab.note = Some(why.into());
    }
}

/// Pause or Resume, one tick, and the tick shown.
fn clock(ui: &Ui, app: &mut App) {
    let link = app.pairing.link.clone();
    let off = |r: &Request| {
        link.as_ref()
            .map_or(Some("pair with a game first"), |l| r.refusal(l))
    };
    let paused = link.as_ref().is_some_and(|l| l.paused);
    let at_rest = app.pairing.held && link.as_ref().is_some_and(|l| l.own.is_some());
    let (label, request) = if paused {
        ("Resume", Request::Resume)
    } else if at_rest {
        ("Play", Request::Mode { play: true, here: false })
    } else {
        ("Pause", Request::Pause)
    };
    if controls::action_off(ui, label, "physics-pause", off(&request)) {
        app.pairing.requests.push(request);
    }
    controls::same_line_if_fits(ui, "Step 1 tick");
    let step_off = match link.as_ref().map(|l| &l.step) {
        None => Some("pair with a game first"),
        Some(Route::Refused(why)) => Some(*why),
        Some(Route::Rest | Route::Session) => None,
    };
    if controls::action_off(ui, "Step 1 tick", "physics-step", step_off) {
        app.pairing.requests.push(Request::Step(1));
    }
    if let Some(s) = app.physics_lab.samples().back() {
        let tick = format!("tick {}", s.tick);
        controls::same_line_if_fits(ui, &tick);
        controls::readout(ui, &tick, None);
    }
}

/// What the list is gathered around.
fn around(ui: &Ui, app: &mut App) {
    let lab = &app.physics_lab;
    let (focus, mut radius) = (lab.focus.clone(), lab.radius);
    let selected = lab.subject().and_then(|s| s.object.clone());
    let mut to = None;
    let mut near = !focus.is_empty();
    if controls::toggle(ui, "Nearby only", "physics-near", &mut near) {
        to = Some(if near {
            "player.0".to_owned()
        } else {
            String::new()
        });
    }
    if let Some(id) = selected.filter(|id| *id != focus) {
        ui.same_line();
        if controls::ghost(ui, "Around selection", "physics-around") {
            to = Some(id);
        }
    }
    let mut changed = false;
    if !focus.is_empty() {
        controls::note(ui, &format!("Around {focus}"), None);
        changed = ui.slider_f32("Radius##physics-radius", &mut radius, 1.0, 100.0);
    }
    if to.is_some() || changed {
        app.physics_lab.look_at(&to.unwrap_or(focus), radius);
    }
}

fn list(ui: &Ui, app: &mut App) {
    let lab = &app.physics_lab;
    let shown = lab.bodies.len();
    let more = if lab.more { ", more not listed" } else { "" };
    controls::note(ui, &format!("{shown} of {} bodies{more}", lab.total), None);
    let subject = lab.subject();
    let mut chose = None;
    ui.child_window("##physics-bodies")
        .size([0.0, ROWS * ui.text_line_height_with_spacing()])
        .build(ui, || {
            for b in &lab.bodies {
                let on = subject.is_some_and(|s| {
                    s.entity.as_ref() == Some(&b.entity)
                        || s.entity.is_none() && s.object.is_some() && s.object == b.object
                });
                let name = b
                    .object
                    .clone()
                    .unwrap_or_else(|| format!("body {}", b.entity));
                let row = format!(
                    "{name}  {}  {:.2} wu/s##physics-body-{}",
                    b.state,
                    length(b.velocity),
                    b.entity
                );
                if ui.selectable_config(row).selected(on).build() {
                    chose = Some(Subject {
                        object: b.object.clone(),
                        entity: Some(b.entity.clone()),
                    });
                }
            }
            for t in &lab.transients {
                let on = subject.is_some_and(|s| s.object.as_ref() == Some(&t.id));
                let speed = t
                    .velocity
                    .map_or_else(String::new, |v| format!("  {:.2} wu/s", length(v)));
                let row = format!("{}{speed}##physics-shot-{}", t.id, t.id);
                if ui.selectable_config(row).selected(on).build() {
                    chose = Some(Subject::object(&t.id));
                }
            }
        });
    if chose.is_some() {
        app.physics_lab.select(chose);
    }
}

fn vec_text(v: Option<[f64; 3]>) -> String {
    v.map_or_else(
        || "not read".to_owned(),
        |v| format!("{:.2}, {:.2}, {:.2}", v[0], v[1], v[2]),
    )
}

/// The followed body: its shown sample, the speed's run and the events.
fn followed(ui: &Ui, app: &mut App) {
    let lab = &app.physics_lab;
    let Some(subject) = lab.subject() else {
        controls::note(ui, "Choose a body or projectile to follow it", None);
        return;
    };
    theme::group_header(ui, "Followed");
    controls::note(ui, &subject.label(), None);
    if let Some(name) = &lab.name {
        controls::note(ui, name, None);
    }
    if lab.gone {
        controls::note(ui, "Not in the world at the last read", Some(theme::WARN));
    }
    let (mut stop, mut clear) = (false, false);
    stop |= controls::ghost(ui, "Stop following", "physics-deselect");
    ui.same_line();
    clear |= controls::ghost(ui, "Clear history", "physics-clear");
    if let Some((_, s)) = lab.cursor() {
        let line = |text: String| controls::note(ui, &text, None);
        line(format!("Position: {}", vec_text(Some(s.pos))));
        line(format!("Velocity: {}", vec_text(s.velocity)));
        line(format!("Spin: {}", vec_text(s.angular_velocity)));
        line(format!("Facing: {}", vec_text(s.forward)));
        line(format!(
            "Body: {}",
            s.state.as_deref().unwrap_or("not listed")
        ));
        match &s.contacts {
            None => line("Contacts: not read".into()),
            Some(rows) if rows.is_empty() => line("Contacts: none listed".into()),
            Some(rows) => {
                for r in rows {
                    line(format!(
                        "Touching {}: {} points, impulse {:.2}, separation {:.3}",
                        r.partner, r.points, r.impulse, r.distance
                    ));
                }
            }
        }
        let speeds: Vec<f32> = lab
            .samples()
            .iter()
            .filter_map(|s| s.speed.map(|v| v as f32))
            .collect();
        if speeds.len() > 1 {
            line(format!("Speed over {} samples", speeds.len()));
            ui.plot_lines("##physics-speed", &speeds);
        }
    } else {
        controls::note(ui, "No sample yet", None);
    }
    ui.child_window("##physics-events")
        .size([0.0, ROWS * ui.text_line_height_with_spacing()])
        .build(ui, || {
            for e in lab.events().iter().rev() {
                controls::note(ui, &format!("{}  {}", e.tick, e.text), None);
            }
        });
    if stop {
        app.physics_lab.select(None);
    } else if clear {
        app.physics_lab.clear_history();
    }
}
