//! What a cutscene of the disc does, its helpers' part of it included
//! (docs/apps/studio/cinematics.md, "Halo 2's own cutscenes"): every call
//! of its script and of the scripts it calls and wakes, each at its tick,
//! and what those calls have on at any tick (the lens, the black bars, the
//! light, and which objects are there). No UI and no map.
//!
//! A script a scene calls or wakes starts at the call's tick. The clock is
//! [`set_piece`](super::set_piece)'s, which counts no time for one that is
//! called, so the scene stays as long as its timeline says.
//!
//! A cutscene is often one script that calls a script for each scene. What
//! the scenes before this one left on is [`before`]: read only when a single
//! script calls it, for with two there is no telling which came first.

use hs::cinematic::Track;

use super::set_piece::{Call, SetPiece};

/// How deep a script that calls a script is followed.
const DEPTH: usize = 6;
/// The most calls a cutscene comes to with its helpers'.
const MOST: usize = 20_000;

/// The set piece of a script by its name.
pub type Scripts<'a> = &'a dyn Fn(&str) -> Option<SetPiece>;

/// The script `call` starts, by its name.
fn starts(call: &Call) -> Option<&str> {
    if call.track == Track::Script.name() {
        return Some(&call.call);
    }
    call.call.eq_ignore_ascii_case("wake").then(|| call.args.first().map(String::as_str))?
}

/// The calls of `piece` and of what it starts, in tick order. Only its own
/// keep their place in its source.
pub fn whole(piece: &SetPiece, scripts: Scripts<'_>) -> Vec<Call> {
    let mut out = Vec::new();
    lay(piece, 0, scripts, &mut vec![piece.name.to_ascii_lowercase()], &mut out);
    out.sort_by_key(|c| c.tick);
    out
}

fn lay(piece: &SetPiece, at: u32, scripts: Scripts<'_>, inside: &mut Vec<String>, out: &mut Vec<Call>) {
    for c in &piece.calls {
        if out.len() >= MOST {
            return;
        }
        let tick = at.saturating_add(c.tick);
        let own = inside.len() == 1;
        let span = if own { c.span } else { (0, 0) };
        out.push(Call { tick, span, top: own && c.top, ..c.clone() });
        let Some(name) = starts(c).map(str::to_ascii_lowercase) else { continue };
        if inside.len() > DEPTH || inside.contains(&name) {
            continue;
        }
        let Some(helper) = scripts(&name) else { continue };
        inside.push(name);
        lay(&helper, tick, scripts, inside, out);
        inside.pop();
    }
}

/// What ran before cutscene `name` in the one script that calls it, in the
/// order it ran. `callers` gives the scripts that call a script.
pub fn before(name: &str, callers: &dyn Fn(&str) -> Vec<String>, scripts: Scripts<'_>) -> Vec<Call> {
    let mut done = vec![name.to_ascii_lowercase()];
    let mut parts: Vec<Vec<Call>> = Vec::new();
    let mut scene = name.to_owned();
    while done.len() <= DEPTH {
        let calling = callers(&scene);
        let [caller] = calling.as_slice() else { break };
        if done.contains(&caller.to_ascii_lowercase()) {
            break;
        }
        let Some(piece) = scripts(caller) else { break };
        let Some(nth) = piece.calls.iter().position(|c| starts(c).is_some_and(|n| n.eq_ignore_ascii_case(&scene))) else { break };
        // Each scene runs to its end before the next one starts, so they
        // stay in the order they are called in.
        let part = piece.calls[..nth].iter().flat_map(|c| match starts(c).and_then(scripts) {
            Some(helper) => whole(&helper, scripts),
            None => vec![c.clone()],
        });
        parts.push(part.collect());
        done.push(caller.to_ascii_lowercase());
        scene.clone_from(caller);
    }
    parts.into_iter().rev().flatten().collect()
}

fn is(call: &Call, name: &str) -> bool {
    call.call.eq_ignore_ascii_case(name)
}

fn bare(arg: &str) -> &str {
    let arg = arg.trim();
    arg.strip_prefix('"').and_then(|a| a.strip_suffix('"')).unwrap_or(arg)
}

/// Argument `i` as a number.
pub fn number(call: &Call, i: usize) -> Option<f64> {
    call.args.get(i)?.trim().parse::<f64>().ok().filter(|v| v.is_finite())
}

/// Arguments `i` and the two after it, as a colour.
pub fn colour(call: &Call, i: usize) -> Option<[f64; 3]> {
    Some([number(call, i)?, number(call, i + 1)?, number(call, i + 2)?])
}

/// The lens goes to `degrees` over `ticks` from `tick`.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Lens {
    pub tick: u32,
    pub degrees: f64,
    pub ticks: u32,
}

/// Every change of the lens. What was set before is there at tick 0.
pub fn lenses(before: &[Call], calls: &[Call]) -> Vec<Lens> {
    let of = |c: &Call| {
        let degrees = is(c, "camera_set_field_of_view").then(|| number(c, 0))?.filter(|v| *v > 0.0 && *v < 180.0)?;
        Some(Lens { tick: c.tick, degrees, ticks: c.ticks.unwrap_or(0) })
    };
    let had = before.iter().rev().find_map(of).map(|l| Lens { tick: 0, ticks: 0, ..l });
    had.into_iter().chain(calls.iter().filter_map(of)).collect()
}

/// The lens at `tick`, degrees. None while no script has set it: the game's
/// own.
pub fn lens_at(lenses: &[Lens], tick: u32) -> Option<f64> {
    let own = f64::from(crate::camera::DEFAULT_FOV);
    let mut now: Option<f64> = None;
    let on = |l: &Lens| l.tick <= tick;
    for (i, l) in lenses.iter().enumerate().filter(|(_, l)| on(l)) {
        // The next change takes over from where this one had got to.
        let until = lenses.get(i + 1).filter(|n| on(n)).map_or(tick, |n| n.tick);
        let gone = until - l.tick;
        let from = now.unwrap_or(own);
        now = Some(if gone >= l.ticks { l.degrees } else { from + (l.degrees - from) * f64::from(gone) / f64::from(l.ticks) });
    }
    now
}

fn until<'a>(before: &'a [Call], calls: &'a [Call], tick: u32) -> impl Iterator<Item = &'a Call> {
    before.iter().chain(calls.iter().filter(move |c| c.tick <= tick))
}

/// Whether the game's black bars are up at `tick`.
pub fn bars(before: &[Call], calls: &[Call], tick: u32) -> bool {
    let set = |c: &Call| match c.call.to_ascii_lowercase().as_str() {
        "cinematic_start" => Some(true),
        "cinematic_stop" => Some(false),
        "cinematic_show_letterbox" | "cinematic_show_letterbox_immediate" => c.args.first().map(|on| yes(on)),
        _ => None,
    };
    until(before, calls, tick).filter_map(set).last().unwrap_or(false)
}

fn yes(arg: &str) -> bool {
    matches!(arg.trim().to_ascii_lowercase().as_str(), "true" | "on" | "1")
}

/// Whether `call` makes the object `name` (true) or takes it away.
fn makes(call: &Call, name: &str) -> Option<bool> {
    let arg = bare(call.args.first()?);
    let named = arg.eq_ignore_ascii_case(name);
    let part = !arg.is_empty() && name.to_ascii_lowercase().contains(&arg.to_ascii_lowercase());
    match call.call.to_ascii_lowercase().as_str() {
        "object_create" | "object_create_anew" => named.then_some(true),
        "object_create_containing" | "object_create_anew_containing" => part.then_some(true),
        "object_destroy" => named.then_some(false),
        "object_destroy_containing" => part.then_some(false),
        _ => None,
    }
}

/// Whether the object `name` is there to be seen at `tick`. One nothing has
/// made by then is, unless the cutscene makes it later.
pub fn there(name: &str, before: &[Call], calls: &[Call], tick: u32) -> bool {
    let (mut made, mut hidden) = (None, false);
    for c in until(before, calls, tick) {
        if let Some(now) = makes(c, name) {
            (made, hidden) = (Some(now), false);
        }
        if is(c, "object_hide") && c.args.first().is_some_and(|a| bare(a).eq_ignore_ascii_case(name)) {
            hidden = c.args.get(1).is_some_and(|on| yes(on));
        }
    }
    let later = || calls.iter().any(|c| makes(c, name) == Some(true));
    !hidden && made.unwrap_or_else(|| !later())
}

/// One of the two lights with a direction.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Ray {
    /// Towards the light.
    pub towards: [f32; 3],
    pub colour: [f32; 3],
}

/// The light a cutscene puts on its actors.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Light {
    pub primary: Option<Ray>,
    pub secondary: Option<Ray>,
    pub ambient: Option<[f32; 3]>,
}

/// Pitch, yaw (degrees) and a colour, as the game takes them
/// (docs/engine/native-render/objects/native-objects.md): it keeps the way
/// the light goes, which is from there.
fn ray(call: &Call) -> Option<Ray> {
    let (pitch, yaw) = (number(call, 0)?.to_radians(), number(call, 1)?.to_radians());
    let towards = [yaw.cos() * pitch.cos(), yaw.sin() * pitch.cos(), pitch.sin()];
    Some(Ray { towards: towards.map(|v| v as f32), colour: colour(call, 2)?.map(|v| v as f32) })
}

/// The light the cutscene has on at `tick`. None while no script has set
/// any.
pub fn light(before: &[Call], calls: &[Call], tick: u32) -> Option<Light> {
    let mut light = Light::default();
    for c in until(before, calls, tick) {
        match c.call.to_ascii_lowercase().as_str() {
            "cinematic_lighting_set_primary_light" => light.primary = ray(c).or(light.primary),
            "cinematic_lighting_set_secondary_light" => light.secondary = ray(c).or(light.secondary),
            "cinematic_lighting_set_ambient_light" => light.ambient = colour(c, 0).map(|v| v.map(|v| v as f32)).or(light.ambient),
            _ => {}
        }
    }
    (light != Light::default()).then_some(light)
}

/// The picture covered by a colour: `fade_out` to it, and `fade_in` from it.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Cover {
    pub at: u32,
    pub end: u32,
    pub colour: [f64; 3],
    /// How long it comes over the picture, and goes.
    pub come: u32,
    pub go: u32,
    /// Both of its calls are the cutscene's.
    pub whole: bool,
    /// The places in `calls` of its calls.
    pub calls: [Option<usize>; 2],
}

/// Every cover of a cutscene `ticks` long. A `fade_out` nothing brings back
/// lasts to the end, and a `fade_in` by itself covers the picture from its
/// own start.
pub fn covers(calls: &[Call], ticks: u32) -> Vec<Cover> {
    let mut all: Vec<Cover> = Vec::new();
    let mut open: Option<Cover> = None;
    let cover = |at: u32, colour, come, call| Cover { at, end: ticks.max(at + 1), colour, come, go: 0, whole: false, calls: [Some(call), None] };
    for (i, c) in calls.iter().enumerate() {
        let (out, back) = (is(c, "fade_out"), is(c, "fade_in"));
        let Some(colour) = (out || back).then(|| colour(c, 0)).flatten() else { continue };
        let over = c.ticks.or_else(|| number(c, 3).map(|v| v.max(0.0) as u32)).unwrap_or(0);
        if out {
            if let Some(had) = open.take() {
                all.push(Cover { end: c.tick.max(had.at + 1), ..had });
            }
            open = Some(cover(c.tick, colour, over, i));
            continue;
        }
        let end = |at: u32| c.tick.saturating_add(over).max(at + 1);
        match open.take() {
            Some(had) => all.push(Cover { end: end(had.at), go: over, whole: true, calls: [had.calls[0], Some(i)], ..had }),
            // Nothing covered the picture: one that takes no time shows
            // nothing.
            None if over == 0 => {}
            None => all.push(Cover { end: end(c.tick), go: over, calls: [None, Some(i)], ..cover(c.tick, colour, 0, i) }),
        }
    }
    all.extend(open);
    all
}

#[cfg(test)]
#[path = "told_tests.rs"]
mod tests;
