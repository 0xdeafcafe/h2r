//! Every light of the level by kind, and the places that use the picked one.

use super::look;
use crate::app::light_hand::placement;
use crate::app::lighting::{self, LightKind, Row};
use crate::ui::kit::feedback::Level;
use crate::ui::kit::icon::Icon;
use crate::ui::kit::row;
use crate::ui::screens::world::land;
use crate::ui::shell::Cx;

fn icon(row: &Row) -> Icon {
    match row.kind() {
        LightKind::Sun => Icon::Sun,
        _ if row.cone.is_some() => Icon::Spot,
        _ => Icon::Light,
    }
}

/// What a kind of light is called over its rows, and what it is.
fn kind_words(kind: LightKind) -> (&'static str, &'static str) {
    match kind {
        LightKind::Placed => ("Placed", "Lights that stand in the level"),
        LightKind::Tag => ("Lights it has", "Every light the level knows. Objects and effects have theirs from here"),
        LightKind::Emitter => ("Glowing surfaces", "Light the game gives to surfaces that glow. They are listed while it runs"),
        LightKind::Sun => ("Sun and sky", "The sky's own lights"),
    }
}

/// One light. Its place in the level is gone to with a double click.
fn light(cx: &mut Cx<'_, '_>, id: &str, r: &Row, depth: usize) {
    let on = cx.app.lighting_tool.selected.as_deref() == Some(r.id.as_str());
    let (note, does) = (look::note(r), look::does(r));
    let at = placement(&r.id).filter(|_| r.kind() == LightKind::Placed);
    let row = row::Row::new(id, &r.name).icon(icon(r)).note(&note).tree(depth, None).selected(on, cx.focused).does(&does);
    let row = if at.is_some() { row.trail_on_hover(Icon::Delete, "Remove", "Takes this light out of the level") } else { row };
    let hit = row.show(cx.ui);
    if let Some(i) = at.filter(|_| hit.trail) {
        cx.app.light_remove(i);
    } else if hit.opened {
        let done = lighting::frame(cx.app, r);
        super::told(cx.app, done);
    } else if hit.clicked {
        cx.app.light_pick(Some(r.id.clone()));
    }
}

/// The lights that use the picked one's tag.
pub(super) fn users(cx: &mut Cx<'_, '_>, of: &Row) {
    let same = |r: &&Row| r.kind() == LightKind::Placed && r.tag.is_some() && r.tag == of.tag;
    let users: Vec<Row> = cx.app.lighting_tool.rows.iter().filter(same).cloned().collect();
    for r in &users {
        let id = format!("light-user-{}", r.id);
        light(cx, &id, r, 0);
    }
}

pub(super) fn list(cx: &mut Cx<'_, '_>, glow_only: bool) {
    let ui = cx.ui;
    let mut near = cx.app.lighting_tool.in_view;
    if land::tick(ui, "light-in-view", "Show", "Only those in the picture", "Leaves out the lights the camera does not see", &mut near) {
        cx.app.lighting_tool.in_view = near;
    }
    let rows = cx.app.lighting_tool.rows.clone();
    let here = cx.app.bsp_now().filter(|_| cx.app.bsp_only());
    let mut any = false;
    for kind in LightKind::ALL {
        if glow_only && kind != LightKind::Emitter {
            continue;
        }
        let of: Vec<&Row> = rows
            .iter()
            .filter(|r| {
                r.kind() == kind
                    && (!near || r.in_view)
                    && (here.is_none() || in_bsp(kind, here, r.bsp.or_else(|| r.position.and_then(|position| cx.app.bsp_at(position)))))
            })
            .collect();
        if of.is_empty() {
            continue;
        }
        any = true;
        let open = !cx.app.lighting_tool.hidden.contains(&kind);
        let (name, does) = kind_words(kind);
        let count = of.len().to_string();
        let hit = row::Row::new(&format!("lights-{}", kind.name()), name).note(&count).tree(0, Some(open)).does(does).show(ui);
        if hit.fold.is_some() || hit.clicked {
            if open {
                cx.app.lighting_tool.hidden.insert(kind);
            } else {
                cx.app.lighting_tool.hidden.remove(&kind);
            }
        }
        if open {
            for r in of {
                light(cx, &format!("lights-{}", r.id), r, 1);
            }
        }
    }
    if !any {
        let words = if near {
            "Turn off the picture filter to see more lights."
        } else if glow_only && cx.app.pairing.published.is_none() {
            "Play the level to read its glowing surfaces."
        } else if here.is_some() {
            "No lights match in this BSP. Turn off Only this BSP to browse the level."
        } else {
            "There are no lights in this list."
        };
        land::say(ui, Level::Info, words);
    }
}

fn in_bsp(kind: LightKind, here: Option<u16>, light: Option<u16>) -> bool {
    here.is_none() || matches!(kind, LightKind::Tag | LightKind::Sun) || here == light
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn light_browser_filters_positioned_lights_by_bsp_and_keeps_shared_tags() {
        assert!(in_bsp(LightKind::Placed, Some(2), Some(2)));
        assert!(!in_bsp(LightKind::Placed, Some(2), Some(1)));
        assert!(!in_bsp(LightKind::Emitter, Some(2), None));
        assert!(in_bsp(LightKind::Tag, Some(2), None));
        assert!(in_bsp(LightKind::Emitter, None, None));
    }
}
