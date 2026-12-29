//! How near the open map is to what a map can hold, with everything that
//! stands in it, before it is built (docs/apps/studio/whole-levels.md, "What
//! fits"). A bar that is over is amber and says by how much: nothing here
//! refuses anything.

use starter_map::takes::{Limit, Takes};

use super::land;
use crate::ui::kit::feedback::Level;
use crate::ui::kit::field::Shown;
use crate::ui::kit::tips::Tip;
use crate::ui::kit::tokens as t;
use crate::ui::kit::words::thousands;
use crate::ui::shell::Cx;

/// Those that always have a row. The others have one once they are over.
const ALWAYS: [&str; 2] = ["solid_faces", "rooms"];

/// The row's name, which has a column's room, and what it counts.
fn said(limit: &Limit) -> (&'static str, &'static str) {
    match limit.key {
        "solid_faces" => ("Faces", "Solid faces of the map itself, which players and shots hit. A placed object's are its own"),
        "solid_planes" => ("Flat sides", "The different planes its solid faces lie in"),
        "solid_edges" => ("Edges", "Edges of its solid faces"),
        "solid_corners" => ("Corners", "Corners of its solid faces"),
        "object_faces" => ("One object's faces", "The most solid faces any one placed object has. One with too many is parted when the map is built"),
        "objects" => ("Objects", "Placed objects that keep solid faces of their own"),
        "materials" => ("Materials", "The different materials its faces wear"),
        "rooms" => ("Rooms", "What the map is cut into, so that only what can be seen is drawn"),
        _ => (limit.what, "How much of it a map can hold"),
    }
}

/// By how much the first of them is over, and what helps.
fn over(takes: &Takes) -> Option<String> {
    let first = takes.passed().next()?;
    Some(format!("{} {} over. Slice or delete to make room.", thousands(first.over()), first.what.to_lowercase()))
}

pub(super) fn draw(cx: &mut Cx<'_, '_>, id: &str, open: &mut bool) {
    let ui = cx.ui;
    let takes = cx.app.structures_take().map(|answer| answer.cloned().map_err(str::to_owned));
    let note = match &takes {
        Some(Ok(takes)) if !takes.fits() => "not built until it fits",
        None => "counting",
        Some(_) => "",
    };
    if !land::limits_band(cx, id, note, open) {
        return;
    }
    let takes = match takes {
        None => {
            crate::perf::keep_drawing("the map's count");
            return land::progress(ui, None);
        }
        Some(Err(why)) => return land::say(ui, Level::Info, &format!("Not counted yet: {why}")),
        Some(Ok(takes)) => takes,
    };
    for limit in takes.limits.iter().filter(|l| ALWAYS.contains(&l.key) || l.is_passed()) {
        let (name, does) = said(limit);
        let row = format!("{id}-{}", limit.key);
        let tip = Tip::new(name, does);
        land::property(ui, &row, tip, None, |w| {
            let along = limit.value as f32 / limit.max.max(1) as f32;
            let ink = if limit.is_passed() { t::LIMIT_WARN } else { t::VALUE };
            Shown::new(&row, tip, &thousands(limit.value), w).meter(ui, along, ink, &format!("of {}", thousands(limit.max)));
        });
    }
    if let Some(words) = over(&takes) {
        land::say(ui, Level::Warning, &words);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn what_is_over_says_by_how_much_and_what_helps() {
        let limit = |key, what, value, max| Limit { key, what, value, max };
        let mut takes = Takes { triangles: 0, limits: vec![limit("solid_faces", "Solid faces", 34_231, 32_767), limit("rooms", "Rooms", 4, 128)] };
        assert_eq!(over(&takes).as_deref(), Some("1,464 solid faces over. Slice or delete to make room."));
        takes.limits[0].value = 32_767;
        assert_eq!(over(&takes), None);
    }
}
