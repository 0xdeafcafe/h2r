//! A thing of the level a script names: its picture, what it is in a few
//! words, and the way to it.

use std::collections::BTreeMap;

use script_names::{Name, Target};

use crate::app::App;
use crate::app::pools::words as title;
use crate::fields::view_as::WORLD_UNIT_METRES;
use crate::ui::kit::code::name_icon;
use crate::ui::kit::icon::Icon;
use crate::ui::kit::layout::{Area, Pad, Stick};
use crate::ui::kit::tokens::{self as t, size, space};
use crate::ui::kit::words::fit;
use crate::ui::kit::{card, icon};
use crate::ui::screens::parts::{leaf, on_glass};
use crate::ui::shell::Cx;

pub(in crate::ui::screens) fn icon_of(name: &Name) -> Icon {
    name_icon(Some(&name.kind))
}

/// The squad a name is of: a squad, or a place in one.
fn squad(name: &Name) -> Option<usize> {
    match name.target.as_ref()? {
        Target::Level { block, indices } if block == "squads" || block == "squads.starting_locations" => indices.first().copied(),
        _ => None,
    }
}

/// The characters of a squad by their tag's path, with how many there are:
/// one for each place it starts from.
fn members(app: &App, squad: usize) -> Vec<(String, usize)> {
    use scenario_edit::encounters::start_character;
    let Some(level) = app.session.scenario() else { return Vec::new() };
    let now = &level.encounters().now;
    let Some(squad) = now.squads.get(squad) else { return Vec::new() };
    let mut all = BTreeMap::<String, usize>::new();
    for start in &squad.starts {
        // A start with no character of its own has the squad's.
        let own = usize::try_from(start_character(start)).ok().or_else(|| usize::try_from(squad.character()).ok());
        if let Some(path) = own.and_then(|n| now.characters.get(n)).and_then(|c| level.tag_name(c.id)) {
            *all.entry(path.to_owned()).or_default() += 1;
        }
    }
    let mut all: Vec<_> = all.into_iter().collect();
    all.sort_by_key(|(_, many)| std::cmp::Reverse(*many));
    all
}

/// `3 Grunts, 2 Jackals`; `16 by 46 m` for a volume; else its own detail.
pub(in crate::ui::screens) fn about(app: &App, name: &Name) -> String {
    if name.kind == "squad" && let Some(squad) = squad(name) {
        let members: Vec<String> = members(app, squad).iter().map(|(path, many)| {
            let word = title(leaf(path));
            if *many == 1 { format!("1 {word}") } else { format!("{many} {word}s") }
        }).collect();
        return if members.is_empty() { "Nobody in it".to_owned() } else { members.join(", ") };
    }
    if let Some([x, y]) = floor(app, name) {
        return format!("{x:.0} by {y:.0} m");
    }
    name.detail.split(" · ").next().unwrap_or_default().to_owned()
}

/// How wide and deep a volume is, in metres.
fn floor(app: &App, name: &Name) -> Option<[f32; 2]> {
    let Some(Target::Level { block, indices }) = &name.target else { return None };
    let index = indices.first().filter(|_| block == "trigger_volumes")?;
    let [x, y, _] = app.session.scenario()?.volumes.triggers.get(*index)?.frame.size;
    Some([x * WORLD_UNIT_METRES, y * WORLD_UNIT_METRES])
}

/// The picture of who is in a squad, with its name on it. The level's own
/// picture stands for what has none.
pub(in crate::ui::screens) fn picture(cx: &mut Cx<'_, '_>, name: &Name, area: Area) {
    let who = squad(name).and_then(|n| members(cx.app, n).into_iter().next()).map(|(path, _)| format!("tag:char:{path}"));
    let drawn = who.and_then(|id| {
        let pic = cx.app.object_picture(&id)?;
        Some((cx.studio.map_list.picture(cx.gpu, &format!("script-thing:{id}"), &pic)?, [pic.width, pic.height]))
    });
    let shown = drawn.or_else(|| level_picture(cx));
    let ui = cx.ui;
    area.draw(ui, |area| {
        area.paint(t::WELL);
        let (a, b) = area.corners();
        if let Some(shown) = shown {
            card::cover(ui, shown, a, b, [0.5; 2]);
        } else {
            let mark = area.stick(Stick::Centre, [size::ICON; 2]);
            icon::draw_at(ui, icon_of(name), mark.corners().0, mark.width(), 0.5);
        }
        label(cx, area, &name.name, &about(cx.app, name));
    });
}

/// The still picture of the level that is open.
pub(in crate::ui::screens) fn level_picture(cx: &mut Cx<'_, '_>) -> Option<card::Shown> {
    let map = cx.app.session.map_name().map(str::to_owned)?;
    let pic = cx.app.campaign_level_picture("halo2", &map).or_else(|| cx.app.test_level_picture(&map))?;
    let id = cx.studio.map_list.picture(cx.gpu, &format!("script-level:{map}"), &pic)?;
    Some((id, [pic.width, pic.height]))
}

/// A name and what it is, on glass at the picture's foot.
pub(in crate::ui::screens) fn label(cx: &Cx<'_, '_>, area: Area, name: &str, about: &str) {
    let ui = cx.ui;
    let glass = area.inset(Stick::BottomLeft, [area.width(), size::TOOL], Pad::all(space::EDGE));
    let room = glass.pad(Pad::sides(space::EDGE, 0.0)).width().floor();
    let name = fit(ui, name, room);
    let wide = |words: &str| ui.calc_text_size(words)[0];
    if name.is_empty() || wide(&name) > room {
        return;
    }
    let both = [(name.as_str(), t::MARK), (about, t::DIM)];
    let parts = if about.is_empty() || wide(&name) + wide(about) + space::WORD * 2.0 > room { &both[..1] } else { &both[..] };
    glass.overlay(ui, |area| on_glass(ui, "script-thing-name", area.corners().0, None, parts));
}
