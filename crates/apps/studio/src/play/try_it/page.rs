//! Trying a tag in the page's game (docs/apps/studio-web/web-play.md, "Trying a
//! tag"): what the Preview pane asks and reads. The steps are
//! `page_play::Trial`'s, and the room is made by the page's worker.

use map::TagId;
use page_play::{Tag, TrialOp, Trying};

use super::{Kind, Part, fired_by, made_of, seats};
use crate::App;
use crate::app::pose_background::{Background, Sweep};

#[derive(Clone, Debug, PartialEq)]
pub enum Op {
    Try { kind: Kind, tag: TagId, seat: Option<String> },
    Stop,
    /// A new one, at the start.
    Again,
    Upright,
    Seat(String),
    Go(Part),
    /// Another weapon in the Spartan's hands.
    Hold(TagId),
}

/// What the pane reads of the trial.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct View {
    pub on: Option<(Kind, TagId)>,
    /// The Spartan has it.
    pub live: bool,
    /// What it waits for.
    pub busy: Option<&'static str>,
    /// The ramps are there: always, in the room.
    pub stage: bool,
    pub seats: Vec<String>,
    pub seat: Option<String>,
    /// The weapon handed over.
    pub holds: Option<TagId>,
    /// What the last thing asked for could not do.
    pub why: Option<String>,
    /// The tags as the room was made of them.
    rev: u64,
}

impl View {
    /// Something was changed since: the room has the tags as they were.
    pub fn old(&self, app: &App) -> bool {
        self.on.is_some() && self.rev != app.tags.rev()
    }
}

/// The tag as both the level and the room know it.
fn named(app: &App, tag: TagId) -> Option<Tag> {
    let entry = app.tags.tag(tag)?;
    Some(Tag { group: entry.group.to_string(), name: entry.name.clone() })
}

/// Why `tag` cannot be tried as `kind`.
pub fn off(app: &App, kind: Kind, tag: TagId) -> Option<String> {
    let Some(entry) = app.tags.tag(tag) else { return Some("The open level does not have it".to_owned()) };
    if !Kind::of(entry.group).contains(&kind) {
        return Some(format!("There is nothing to {} here", if kind == Kind::Damage { "break" } else { kind.id() }));
    }
    if app.pairing.game.trial().is_some() {
        return Some("End the trial that runs first".to_owned());
    }
    app.pairing.game.ready_off()
}

/// Whether the start of `tag` as `kind` is still to be asked of the page.
pub fn waits(app: &App, kind: Kind, tag: TagId) -> bool {
    app.pairing.trial_due.is_some() && app.pairing.trying.on == Some((kind, tag))
}

/// Why the last trial of `tag` as `kind` ended by itself.
pub fn ended(app: &App, kind: Kind, tag: TagId) -> Option<String> {
    app.pairing.game.trial_ended(kind, &named(app, tag)?).map(str::to_owned)
}

pub fn request(app: &mut App, op: Op) -> Result<(), String> {
    let op = match op {
        Op::Try { kind, tag, seat } => return start(app, kind, tag, seat),
        Op::Stop => {
            app.pairing.trial_due = None;
            app.pairing.trying = View::default();
            if app.pairing.game.trial().is_some() {
                app.pairing.game.stop();
            }
            return Ok(());
        }
        Op::Again => TrialOp::Again,
        Op::Upright => TrialOp::Upright,
        Op::Seat(seat) => TrialOp::Seat(seat),
        Op::Go(part) => TrialOp::Go(part),
        Op::Hold(tag) => {
            let weapon = named(app, tag).ok_or("The open level does not have it")?;
            app.pairing.trying.holds = Some(tag);
            TrialOp::Hold(weapon)
        }
    };
    app.pairing.game.trial_does(op);
    Ok(())
}

fn start(app: &mut App, kind: Kind, tag: TagId, seat: Option<String>) -> Result<(), String> {
    if let Some(why) = off(app, kind, tag) {
        return Err(why);
    }
    let missing = "The open level does not have it";
    let (makes, weapon) = if kind == Kind::Fire {
        (None, Some(fired_by(&app.tags, tag)?))
    } else {
        let (object, listed) = made_of(&app.tags, tag)?;
        (Some((named(app, object).ok_or(missing)?, listed.as_str())), None)
    };
    let seats = if kind == Kind::Drive { seats(&app.tags, tag) } else { Vec::new() };
    let Sweep { floor, wall, .. } = Background::grid_colours();
    let trying = Trying {
        kind,
        tag: named(app, tag).ok_or(missing)?,
        makes,
        weapon: weapon.map(|id| named(app, id).ok_or(missing)).transpose()?,
        seat: seat.or_else(|| seats.first().cloned()),
        seats,
        colours: ::try_range::Colours { floor, wall },
    };
    app.pairing.trying = View { on: Some((kind, tag)), holds: weapon, stage: true, rev: app.tags.rev(), ..View::default() };
    app.pairing.trial_due = Some(trying);
    Ok(())
}

/// Once a frame, after the game heard what came of its calls.
pub fn follow(app: &mut App) {
    if app.pairing.trial_due.is_some() {
        return;
    }
    let Some(trial) = app.pairing.game.trial() else {
        app.pairing.trying = View::default();
        return;
    };
    let view = &mut app.pairing.trying;
    view.live = trial.live();
    view.busy = trial.busy();
    view.why = trial.why().map(str::to_owned);
    view.seat = trial.seat().map(str::to_owned);
    if view.seats != trial.seats() {
        view.seats = trial.seats().to_vec();
    }
}
