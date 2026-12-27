//! What a thing let go on the Cinematic's timeline or in its picture
//! becomes (`app::cinematics::acts::dropped`).

use ::workspace::cinematic::timeline::Actor;
use ::workspace::cinematic::Change;

use super::{change, fixed, own};
use crate::app::cinematics::acts::{self, Thing};
use crate::app::cinematics::sheet::On;
use crate::app::{App, tag_api};
use crate::ui::kit::drag::{Cargo, Carried};
use crate::ui::screens::world::level::entry_of;
use crate::ui::shell::Cx;

/// The list a camera point is carried out of.
pub(super) const POINT: &str = "camera-point";

/// Why nothing but these is taken.
const TAKES: &str = "A cinematic takes people, things, sounds, effects and weapons";

/// What letting `carried` go on the timeline does, before the row under it
/// is known. None for what has nothing to do with a cinematic.
pub(super) fn judge(app: &App, carried: &Carried) -> Option<Result<String, String>> {
    let does = match &carried.what {
        Cargo::Tag { class, .. } => match class.trim() {
            "snd!" => "Plays from here. On somebody, they say it",
            "lsnd" => "Plays from here until its bar ends",
            "effe" => "Starts from here",
            "weap" => "On somebody, they hold it",
            class if acts::acts(class) => "Puts it in. On somebody, it plays their part",
            _ => return Some(Err(TAKES.into())),
        },
        Cargo::Thing(thing) => {
            entry_of(thing)?;
            "Puts it in. On somebody, it plays their part"
        }
        Cargo::Entry { of, .. } if of == POINT => "A shot from it",
        _ => return None,
    };
    Some(fixed(app).map_or_else(|| Ok(does.to_owned()), |why| Err(why.to_owned())))
}

/// Where somebody new stands: the surface in the middle of the view, or a
/// little ahead of it.
pub(super) fn ahead(app: &App) -> [f64; 3] {
    let camera = app.session.camera();
    let ray = camera.ray(0.5, 0.5, 1.0);
    let hit = app.session.surface_hit_visible(&ray, &app.layers);
    let (eye, way) = (camera.eye(), camera.forward());
    hit.unwrap_or_else(|| std::array::from_fn(|i| eye[i] + way[i] * 3.0)).map(f64::from)
}

/// The changes `carried` makes at tick `at`, on row `on` if it was let go
/// on one, and what they do in words. `ticks` is how long it is by itself.
pub(super) fn changes(app: &App, carried: &Carried, on: Option<&On>, at: u32, place: [f64; 3], ticks: Option<u32>) -> Result<(String, Vec<Change>), String> {
    if let Some(why) = fixed(app) {
        return Err(why.into());
    }
    let (_, line) = own(app).ok_or(TAKES)?;
    match &carried.what {
        Cargo::Tag { path, class } => acts::dropped(&line, Thing { class, path, on, at, ticks, place: Some(place) }),
        Cargo::Entry { of, key } if of == POINT => Ok((format!("A shot from {key}"), vec![acts::shot_from(key, at)])),
        Cargo::Thing(thing) => {
            let (block, index) = entry_of(thing).ok_or(TAKES)?;
            let name = app.session.scenario().and_then(|s| tag_api::placement_name(s, block, index));
            let name = name.ok_or("The level's scripts have no name for it. Give it one in the World first")?;
            if let Some(On::Actor(_, who)) = on
                && let Some(was) = line.actor(who)
            {
                let to = Actor { object: name.to_owned(), tag: None, ..was.clone() };
                return Ok((format!("{name} plays {who}"), vec![Change::SetActor { actor: who.clone(), to }]));
            }
            let marker = app.session.markers().iter().find(|m| m.block == block && m.index == index);
            let (stands, yaw) = marker.map_or((place, 0.0), |m| (m.position.map(f64::from), f64::from(m.axes[0][1].atan2(m.axes[0][0]))));
            Ok((format!("{name} is in it"), vec![acts::cast(&line, name, stands, yaw)?]))
        }
        _ => Err(TAKES.into()),
    }
}

/// Put `carried` in at tick `at`, on row `on` or on none, and say why not.
pub(super) fn put(cx: &mut Cx<'_, '_>, carried: &Carried, on: Option<&On>, at: u32, place: [f64; 3]) {
    // A sound is as long as it plays.
    let long = match &carried.what {
        Cargo::Tag { path, class } if class.trim() == "snd!" => cx.app.cinematic_heard(path).map(|h| h.ticks),
        _ => None,
    };
    match changes(cx.app, carried, on, at, place, long) {
        Ok((_, changes)) => cx.actions.push(change(changes)),
        Err(why) => cx.app.info(why),
    }
}
