//! Selection and placement edits in the Forge variant's right pane.
use super::*;
use crate::app::forge_variants::{ForgeAction, Open, Thing, target_text, things, value_from_text, value_text};
use crate::app::{Action, App};
use crate::ui::kit::{
    self, disclosure, layout::{self, Len}, menu, row::Row, tips::{self, Tip}, words,
};
use dear_imgui_rs::Ui;
use forge_doc::{BlockKind, Endpoint, Value as FieldValue, games::{ENGINES, GameSet}};
use std::collections::BTreeMap;

pub(super) fn draw(ui: &Ui, app: &mut App, st: &mut ForgeVariantUi, actions: &mut Vec<Action>, turn_degrees: f32) {
    let Some(open) = &app.forge_variants.open else { return };
    let rows = things(&open.doc);
    let world = if app.forge_mode_on() && app.session.map_name() == Some(open.map.as_str()) {
        app.session.selected().and_then(|(block, index)| {
            let scenario = app.session.scenario()?;
            let target = app.forge_target_at(block, index)?;
            Some((target, block, index, scenario))
        })
    } else {
        None
    };
    let selected = open.selected.as_deref().and_then(|target| {
        rows.iter().find(|thing| target_text(thing.target) == target)
    });
    let selected = selected.or_else(|| {
        let (target, ..) = world?;
        rows.iter().find(|thing| thing.target == target)
    });

    if let Some(why) = &st.error {
        crate::ui::states::failed(ui, "The variant was not changed", why);
    }
    if let Some(thing) = selected {
        let name = world
            .filter(|(target, ..)| thing.target == *target && thing.item().is_none())
            .map(|(_, block, index, scenario)| crate::app::props::title(scenario, block, index).name)
            .unwrap_or_else(|| placement_name(thing));
        let target = target_text(thing.target);
        let transform = world.filter(|(target, ..)| *target == thing.target)
            .and_then(|_| app.session.selected_transform());
        let original = transform.as_ref().map_or([0.0; 3], |at| at.ypr());
        let status = if thing.added() && !thing.removed { "Added here" } else { placement_status(thing) };
        if band(ui, st, "forge-picked", &name, status, true) {
            let (rotation, facing) = crate::app::forge_variants::rotation_field(thing.block);
            let mut fields = thing.fields.clone();
            if !thing.removed && !facing && !fields.iter().any(|(field, _)| field == rotation)
                && (thing.added() || transform.is_some())
                && let [Ok(yaw), Ok(pitch), Ok(roll)] = original.map(forge_doc::F32::new)
            {
                fields.push((rotation.to_owned(), FieldValue::Vec3([yaw, pitch, roll])));
            }
            for (field, value) in &fields {
                field_control(ui, st, &target, field, &field_name(field), value, actions);
            }
            if !thing.removed {
                kit::bar::action_group(ui, |row| turn(row, thing, &target, original, turn_degrees, actions));
            }
            for note in &thing.notes {
                if note.starts_with("Area ") || note.starts_with("Shown in a match:") {
                    words::note(ui, note, None);
                }
            }
        }
        if !thing.removed {
            properties(ui, st, &open.doc, thing.block, &target, actions);
        }
    } else if let Some((target, block, index, scenario)) = world {
        let title = crate::app::props::title(scenario, block, index);
        band(ui, st, "forge-picked", &title.name, &title.detail, true);
        properties(ui, st, &open.doc, block, &target_text(target), actions);
    }
    commit_pending(ui, app, st, actions);
    placements(ui, open, st, &rows, selected.map(|thing| thing.target), actions);
    if let Some(tag) = st.open_tag.take() {
        if let Some(id) = app.tag_named(&tag.path, tag.group.as_bytes().try_into().ok()) {
            actions.push(Action::OpenDoc(Doc::Tag(id)));
        } else {
            app.info("This tag is not in the open level");
        }
    }
}

fn group_name(block: BlockKind) -> &'static str {
    match block {
        BlockKind::StartingLocations => "Player starts",
        BlockKind::NetgameFlags => "Goals",
        BlockKind::NetgameEquipment => "Item spawners",
        BlockKind::Vehicles => "Vehicles",
        BlockKind::Weapons => "Weapons",
        BlockKind::Equipment => "Equipment",
        BlockKind::Scenery => "Scenery",
        BlockKind::Crates => "Crates",
        BlockKind::Machines => "Machines",
        BlockKind::SoundScenery => "Sound scenery",
        BlockKind::StartingEquipment => "Starting equipment",
        BlockKind::DeviceGroups => "Device groups",
        BlockKind::Controls => "Controls",
        BlockKind::LightFixtures => "Lights",
        BlockKind::Decals => "Decals",
        BlockKind::Creatures => "Creatures",
    }
}

fn block_icon(block: BlockKind) -> Icon {
    match block {
        BlockKind::Vehicles => Icon::Vehicle,
        BlockKind::Weapons | BlockKind::NetgameEquipment => Icon::Weapon,
        BlockKind::StartingLocations => Icon::Players,
        BlockKind::NetgameFlags => Icon::Flag,
        BlockKind::Scenery => Icon::Scenery,
        BlockKind::SoundScenery => Icon::Sound,
        BlockKind::LightFixtures => Icon::Light,
        _ => Icon::Crate,
    }
}

fn placement_name(thing: &Thing) -> String {
    let name = thing.item().map_or_else(
        || field_name(thing.block.noun()),
        |tag| forge::palette::tag_label(&tag),
    );
    match thing.target {
        Endpoint::Base { index, .. } => format!("{name} {}", u64::from(index) + 1),
        Endpoint::Added(id) => format!("{name} {id}"),
    }
}

fn placement_status(thing: &Thing) -> &'static str {
    if thing.removed {
        "Removed"
    } else if thing.added() {
        "Added"
    } else if thing.fields.iter().any(|(field, _)| field == "position") {
        "Moved"
    } else {
        "Edited"
    }
}

fn placement_matches(thing: &Thing, query: &str) -> bool {
    let path = thing.item().map(|tag| tag.path).unwrap_or_default();
    let text = format!(
        "{} {} {} {} {}",
        placement_name(thing), group_name(thing.block), placement_status(thing),
        target_text(thing.target), path,
    ).to_lowercase().replace('/', "\\");
    query.to_lowercase().replace('/', "\\").split_whitespace().all(|word| text.contains(word))
}

fn placements(
    ui: &Ui,
    open: &Open,
    st: &mut ForgeVariantUi,
    rows: &[Thing],
    selected: Option<Endpoint>,
    actions: &mut Vec<Action>,
) {
    let count = format!("{} changed", rows.len());
    let deletable = selected.filter(|target| rows.iter().any(|thing| thing.target == *target && !thing.removed));
    let opened = st.bands.entry("Placements").or_insert(true);
    form::band_with(ui, "Placements", "Objects", &count, opened, 2.0 * size::TOOL + bar::NEXT, || {
        let locate = crate::ui::kit::button::Tool::new("forge-placement-focus", Icon::Target, "Frame selection", "Brings the picked placement to the middle of the level picture");
        if locate.off(deletable.is_none().then_some("Pick a placement shown in the level")).show(ui) {
            actions.push(Action::FocusSelected);
        }
        bar::next(ui);
        let delete = crate::ui::kit::button::Tool::new("forge-placement-delete", Icon::Delete, "Delete", "Removes the picked placement from the variant");
        if delete.off(deletable.is_none().then_some("Pick a placement to remove")).show(ui)
            && let Some(target) = deletable
        {
            actions.push(Action::Forge(ForgeAction::Delete { target: target_text(target) }));
        }
    });
    if !*opened {
        return;
    }
    let width = ui.content_region_avail()[0];
    kit::field::Search::new("forge-placement-search", "Search placed objects", width)
        .show(ui, &mut st.placement_query, &mut false);
    let mut groups = BTreeMap::<_, Vec<_>>::new();
    for thing in rows.iter().filter(|thing| placement_matches(thing, &st.placement_query)) {
        groups.entry(thing.block).or_default().push(thing);
    }
    if groups.is_empty() {
        words::note(ui, if rows.is_empty() { "This variant places and edits nothing." } else { "No placements match." }, None);
    }
    for (block, group) in groups {
        if !disclosure::fold_count(ui, &format!("{}###forge-placed-kind-{}", group_name(block), block.name()), group.len(), true) {
            continue;
        }
        for thing in group {
            placement_row(ui, open, thing, selected == Some(thing.target), actions);
        }
    }
}

fn placement_row(ui: &Ui, open: &Open, thing: &Thing, focused: bool, actions: &mut Vec<Action>) {
    let target = target_text(thing.target);
    let id = format!("forge-thing-{target}");
    let label = format!("{}###{id}", placement_name(thing));
    let hit = Row::from_label(&label).list()
        .icon(block_icon(thing.block))
        .note(placement_status(thing))
        .selected(focused || open.selection.contains(&target), true)
        .does("Shows this entry's properties. Open its menu for placement actions.")
        .show(ui);
    if hit.clicked || hit.opened {
        let pick = if ui.io().key_ctrl() || ui.io().key_super() {
            ForgeAction::ToggleSelection(target.clone())
        } else {
            let already_picked = open.selected.as_deref() == Some(target.as_str());
            ForgeAction::Select((!already_picked || !open.selection.is_empty()).then(|| target.clone()))
        };
        actions.push(Action::Forge(pick));
    }

    if let Some(_popup) = menu::context(ui, &id, &hit.at) {
        if !thing.removed && menu::MenuRow::from_label(&format!("Delete###forge-delete-{target}"))
            .does("Removes this entry from the variant's map")
            .danger().show(ui)
        {
            actions.push(Action::Forge(ForgeAction::Delete { target: target.clone() }));
        }
        if !thing.added() && menu::MenuRow::from_label(&format!("Restore original###forge-restore-{target}"))
            .does("Puts back the map's original entry and clears the variant edits to it")
            .show(ui)
        {
            actions.push(Action::Forge(ForgeAction::Reset { target }));
        }
    }
}

fn field_name(field: &str) -> String {
    if matches!(field, "palette index" | "item") { return "Object".into(); }
    if matches!(field, "orientation" | "rotation") { return "Rotation".into(); }
    let words = field.replace('_', " ");
    let mut chars = words.chars();
    chars.next().map_or_else(String::new, |first| first.to_uppercase().chain(chars).collect())
}

/// The numbers a field holds, for the fields a number control edits.
fn numbers_of(value: &FieldValue) -> Option<Vec<f32>> {
    match value {
        FieldValue::Float(f) => Some(vec![f.get()]),
        FieldValue::Int(i) => Some(vec![*i as f32]),
        FieldValue::Vec2(v) => Some(v.iter().map(|f| f.get()).collect()),
        FieldValue::Vec3(v) => Some(v.iter().map(|f| f.get()).collect()),
        FieldValue::Vec4(v) => Some(v.iter().map(|f| f.get()).collect()),
        _ => None,
    }
}

/// One field of the selected thing as its typed control: a switch for a
/// bool, a number or a row of numbers, a text box for a text and a read-out
/// for a tag (the item a thing places is chosen from the palette).
fn field_control(
    ui: &Ui,
    st: &mut ForgeVariantUi,
    target: &str,
    field: &str,
    name: &str,
    value: &FieldValue,
    actions: &mut Vec<Action>,
) {
    let key = format!("{target}/{field}");
    let id = format!("forge-field-{key}");
    if let FieldValue::Bool(on) = value {
        if tips::told(ui, crate::ui::kit::button::switch(ui, name, &id, *on), "Turns this property of the picked piece on or off") {
            actions.push(Action::Forge(ForgeAction::Set {
                target: target.to_owned(),
                field: field.to_owned(),
                value: FieldValue::Bool(!*on),
            }));
        }
        return;
    }
    form::Property { id: &id, tip: Tip::new(name, "A field of the picked placement"), fixed: true, ..Default::default() }.show(ui, |width, _| {
        if let Some(mut now) = numbers_of(value) {
            let angles = angle_field(field);
            if angles {
                now.iter_mut().for_each(|angle| *angle = angle.to_degrees());
            }
            let step = if angles { 1.0 } else { 0.05 };
            let precision = if angles { 0 } else { 3 };
            let entry = st.numbers.entry(key.clone()).or_insert_with(|| (now.clone(), now.clone()));
            if entry.0 != now {
                *entry = (now.clone(), now.clone());
            }
            let changed = match value {
                FieldValue::Int(_) => {
                    let mut i = entry.1[0] as i64;
                    let changed = tips::told(ui, crate::ui::kit::number::number_i64(ui, &id, &mut i, width, 0.2, -1_000_000_000, 1_000_000_000), format!("{name}: drag, or type a whole number"));
                    entry.1[0] = i as f32;
                    changed
                }
                FieldValue::Float(_) => tips::told(ui, crate::ui::kit::number::number_f32(ui, &id, &mut entry.1[0], width, step, precision), format!("{name}: drag, or type a number")),
                _ => tips::told(ui, crate::ui::kit::number::number_row_f32(ui, &id, &mut entry.1, width, step, precision, true), format!("{name}: drag a number, or type it")),
            };
            if changed {
                st.pending = Some(Pending {
                    key,
                    target: target.to_owned(),
                    field: field.to_owned(),
                    like: value.clone(),
                });
            }
            return;
        }
        match value {
            FieldValue::Text(_) => {
                let now = value_text(value);
                let draft = st.drafts.entry(key.clone()).or_insert_with(|| (now.clone(), now.clone()));
                if draft.0 != now {
                    *draft = (now.clone(), now.clone());
                }
                crate::ui::kit::field::TextField::new(&id, crate::ui::kit::tips::Tip::new(name, "Type a value to store for this field"), "", width).show(ui, &mut draft.1);
                if ui.is_item_deactivated_after_edit() {
                    actions.push(Action::Forge(ForgeAction::Set {
                        target: target.to_owned(),
                        field: field.to_owned(),
                        value: FieldValue::Text(draft.1.clone()),
                    }));
                }
            }
            FieldValue::Tag(tag) => {
                let leaf = tag.as_ref().map_or_else(|| "None".into(), forge::palette::tag_label);
                let path = tag.as_ref().map_or("", |tag| tag.path.as_str());
                let slot = if tag.is_some() && width >= 2.0 * size::TOOL { size::TOOL } else { 0.0 };
                layout::across(ui, [width, size::FIELD], &[Len::REST, Len::Is(slot)], 0.0, |n, cell| {
                    if n == 0 {
                        kit::field::Shown::new(&id, Tip::new(name, "Chosen from the Forge palette").note(path), &leaf, cell.width()).show(ui);
                    } else if let Some(tag) = tag
                        && crate::ui::kit::button::Tool::new(&format!("{id}-open"), Icon::Open, "Open object tag", "Opens the tag of this placement").show(ui)
                    {
                        st.open_tag = Some(tag.clone());
                    }
                });
            }
            _ => {}
        }
    });
}

fn angle_field(field: &str) -> bool {
    matches!(field, "facing" | "orientation" | "rotation")
}

/// Set the field of the number control that was let go: its numbers as
/// text, read back as a value of the field's type.
fn commit_pending(ui: &Ui, app: &App, st: &mut ForgeVariantUi, actions: &mut Vec<Action>) {
    if st.pending.is_none() || ui.is_any_item_active() {
        return;
    }
    let Some(p) = st.pending.take() else { return };
    let Some((_, held)) = st.numbers.get(&p.key) else { return };
    let text = held.iter().map(|n| if angle_field(&p.field) { n.to_radians() } else { *n }).map(|n| n.to_string()).collect::<Vec<_>>().join(", ");
    match value_from_text(&p.like, &text) {
        // With the own game in Forge a new position is a move, which the
        // game is sent.
        Ok(FieldValue::Vec3(at)) if p.field == "position" && (app.forge_game() || app.forge_mode_on()) => {
            st.error = None;
            actions.push(Action::Forge(ForgeAction::Move { target: p.target, at: at.map(|f| f.get()) }));
        }
        Ok(FieldValue::Vec3(angles)) if angle_field(&p.field) => {
            st.error = None;
            actions.push(Action::Forge(ForgeAction::Rotate { target: p.target, ypr: angles.map(|f| f.get()) }));
        }
        Ok(FieldValue::Float(angle)) if p.field == "facing" => {
            st.error = None;
            actions.push(Action::Forge(ForgeAction::Rotate { target: p.target, ypr: [angle.get(), 0.0, 0.0] }));
        }
        Ok(value) => {
            st.error = None;
            actions.push(Action::Forge(ForgeAction::Set { target: p.target, field: p.field, value }));
        }
        Err(e) => st.error = Some(format!("{}: {e}", p.field)),
    }
}

/// The same properties for a variant row and a selection from the picture.
/// Spawners get team, spare clips and placement at start, starting points
/// get spawn weight, and objects get game types.
fn properties(
    ui: &Ui,
    state: &mut ForgeVariantUi,
    doc: &forge_doc::ForgeDoc,
    block: forge_doc::BlockKind,
    target: &str,
    actions: &mut Vec<Action>,
) {
    use crate::app::forge_variants::{parse_target, props};
    use forge_doc::{OBJECT_BLOCKS, Property, SpawnWeight};
    let Ok(end) = parse_target(target) else { return };
    let now = props(doc, end);
    let mut set = |property: Property| {
        actions.push(Action::Forge(ForgeAction::SetProperty { target: target.to_owned(), property }));
    };
    // One row of chips: `none` clears, the rest set a value.
    let chips = |ui: &Ui, title: &str, key: &str, does: &str, options: &[String], current: Option<usize>| -> Option<Option<usize>> {
        words::muted(ui, title);
        let mut picked = None;
        crate::ui::kit::bar::action_group(ui, |row| {
            for (i, text) in std::iter::once("None".to_owned()).chain(options.iter().cloned()).enumerate() {
                let width = crate::ui::kit::button::filter_chip_width(row.ui(), None, &text);
                let on = current.map_or(0, |c| c + 1) == i;
                if row.item(width, |ui| tips::told(ui, crate::ui::kit::button::filter_chip(ui, None, &text, &format!("forge-prop-{key}-{target}-{i}"), on), does)) && !on {
                    picked = Some(i.checked_sub(1));
                }
            }
        });
        picked
    };
    match block {
        BlockKind::NetgameEquipment => {
            let teams: Vec<String> = (0..forge_doc::PROPERTY_TEAMS).map(|t| (t + 1).to_string()).collect();
            if let Some(p) = chips(ui, "Team", "team", "Whose the piece is: this team's, or anyone's with None", &teams, now.team.map(usize::from)) {
                set(Property::Team(p.map(|t| t as u8)));
            }
            let clips: Vec<String> = (0..=forge_doc::SPARE_CLIPS_MAX).map(|c| c.to_string()).collect();
            if let Some(p) = chips(ui, "Spare clips", "clips", "How many spare clips the weapon lies there with", &clips, now.spare_clips.map(usize::from)) {
                set(Property::SpareClips(p.map(|c| c as u8)));
            }
            if tips::told(ui, crate::ui::kit::button::switch(ui, "Placed at round start", &format!("forge-prop-start-{target}"), !now.held), "Puts the piece on the map as a round starts, not only once it respawns") {
                set(Property::PlaceAtStart(if now.held { None } else { Some(false) }));
            }
        }
        BlockKind::StartingLocations => {
            let weights = vec!["Low".to_owned(), "High".to_owned()];
            let current = now.weight.map(|w| usize::from(w == SpawnWeight::High));
            if let Some(p) = chips(ui, "Spawn weight", "weight", "How likely the game is to start a player here", &weights, current) {
                set(Property::Weight(p.map(|i| if i == 0 { SpawnWeight::Low } else { SpawnWeight::High })));
            }
        }
        b if OBJECT_BLOCKS.contains(&b) => {
            if let Some(next) = game_checks(ui, state, target, now.games.unwrap_or(GameSet::ALL)) {
                set(Property::Games((next != GameSet::ALL).then_some(next)));
            }
        }
        BlockKind::Vehicles => {
            if band(ui, state, "forge-game-types", "Game types", "From the level", true) {
                words::note(ui, "Vehicle availability follows the level and the game type.", None);
            }
        }
        _ => {}
    }
}

/// Draw all seven game types for an object. Item spawners use their slot fields.
fn game_checks(ui: &Ui, state: &mut ForgeVariantUi, target: &str, games: GameSet) -> Option<GameSet> {
    let mut enabled = games.engines();
    let count = enabled.len();
    let note = format!("{count} of {}", ENGINES.len());
    if !band(ui, state, "forge-game-types", "Game types", &note, true) {
        return None;
    }
    let mut changed = false;
    layout::column(ui, |column| {
        for engines in ENGINES.chunks(2) {
            column.band(size::ROW, |row| {
                layout::across(ui, row.size(), &[Len::REST; 2], space::WORD, |n, cell| {
                    let Some(&(index, label)) = engines.get(n) else { return };
                    let on = games.has(index);
                    let id = format!("forge-prop-game-{target}-{index}");
                    let hit = Row::new(&id, label).list().tick(on)
                        .does("Press Space or click to use the piece in this game type")
                        .off((on && count == 1).then_some("Keep at least one game type ticked"))
                        .show_width(ui, cell.width());
                    if hit.clicked {
                        enabled.retain(|&engine| engine != index);
                        if !on { enabled.push(index); }
                        changed = true;
                    }
                });
            });
        }
    });
    let next = GameSet::of(&enabled);
    (changed && !next.is_empty()).then_some(next)
}

/// Turn an entry a step either way: a rotation of its own.
fn turn(
    row: &mut kit::bar::ActionGroup,
    thing: &Thing,
    target: &str,
    original: [f32; 3],
    degrees: f32,
    actions: &mut Vec<Action>,
) {
    use crate::app::forge_variants::rotation_field;
    let (field, _) = rotation_field(thing.block);
    let now = thing
        .fields
        .iter()
        .find(|(name, _)| name == field)
        .map(|(_, v)| match v {
            FieldValue::Float(f) => [f.get(), 0.0, 0.0],
            FieldValue::Vec3(v) => v.map(|f| f.get()),
            _ => original,
        })
        .unwrap_or(original);
    for (label, sign) in [("Turn left", -1.0), ("Turn right", 1.0)] {
        let id = format!("forge-turn-{sign}-{target}");
        let words = format!("{label} {degrees}°");
        let does = format!("Turns the placement by {degrees} degrees");
        if row.show(Button::new(&id, &words, &does)) {
            let mut ypr = now;
            ypr[0] += sign * degrees.to_radians();
            actions.push(Action::Forge(ForgeAction::Rotate { target: target.to_owned(), ypr }));
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::app::forge_variants::{Origin, props, set_property, tests::doc};
    use crate::headless::{Headless, ONE_CONTEXT};
    use forge_doc::{OpId, Property, TagKey};

    #[test]
    fn placement_search_matches_the_kind_origin_and_whole_tag_path() {
        let thing = Thing {
            target: Endpoint::Added(OpId(1)),
            block: BlockKind::Crates,
            removed: false,
            fields: vec![(
                "palette index".to_owned(),
                FieldValue::Tag(Some(TagKey {
                    group: "bloc".into(),
                    path: "objects\\invented\\crate".into(),
                })),
            )],
            notes: Vec::new(),
            piece: None,
        };
        assert_eq!(placement_name(&thing), "Crate 1");
        assert!(placement_matches(&thing, "crates invented/crate added"));
        assert!(!placement_matches(&thing, "barrel"));
    }

    fn frame(h: &mut Headless, app: &mut App, st: &mut ForgeVariantUi) {
        let mut actions = Vec::new();
        h.draw(|ui| {
            ui.window("Forge objects")
                .position([20.0, 20.0], dear_imgui_rs::Condition::Always)
                .size([360.0, 660.0], dear_imgui_rs::Condition::Always)
                .build(|| draw(ui, app, st, &mut actions, 15.0));
        }).unwrap();
        for action in actions {
            app.dispatch(action);
        }
    }

    fn click(h: &mut Headless, app: &mut App, st: &mut ForgeVariantUi, id: &str) {
        let (_, at) = h.scene.find(id).unwrap();
        for down in [false, true, false] {
            h.mouse(at, down);
            frame(h, app, st);
        }
        frame(h, app, st);
    }

    #[test]
    fn selecting_a_row_shows_seven_checks_and_the_last_game_stays_on() {
        let _context = ONE_CONTEXT.lock().unwrap_or_else(|e| e.into_inner());
        let mut h = Headless::new([480.0, 720.0], 1.0).unwrap();
        let mut app = App::new();
        let mut variant = doc("Game checks");
        variant.ops.clear();
        let item = TagKey { group: "bloc".into(), path: "objects\\invented\\crate".into() };
        let added = crate::app::forge_variants::place(&mut variant, BlockKind::Crates, item, [0.0; 3]).unwrap();
        assert_eq!(variant.format, forge_doc::FORMAT, "a placement uses the base format");
        let target = Endpoint::Added(added.id);
        set_property(&mut variant, None, target, Property::Games(Some(GameSet::of(&[1, 2])))).unwrap();
        assert_eq!(variant.format, forge_doc::FORMAT_ENTRIES);
        app.forge_variants.open = Some(Open::new("game-checks", Origin::Store, variant));
        let mut st = ForgeVariantUi::default();

        frame(&mut h, &mut app, &mut st);
        click(&mut h, &mut app, &mut st, "##forge-thing-added:1");
        assert_eq!(app.forge_variants.open.as_ref().unwrap().selected.as_deref(), Some("added:1"));
        for (engine, _) in ENGINES {
            assert!(h.scene.find(&format!("##forge-prop-game-added:1-{engine}")).is_ok());
        }
        assert!(h.controls.iter().any(|control| control.shown == "2 of 7"));

        click(&mut h, &mut app, &mut st, "##forge-prop-game-added:1-1");
        let open = app.forge_variants.open.as_ref().unwrap();
        assert_eq!(props(&open.doc, target).games, Some(GameSet::of(&[2])));
        assert!(h.controls.iter().any(|control| control.shown == "1 of 7"));

        let before = open.doc.clone();
        click(&mut h, &mut app, &mut st, "##forge-prop-game-added:1-2");
        assert_eq!(app.forge_variants.open.as_ref().unwrap().doc, before);
        assert!(h.controls.iter().any(|control| control.shown == "1 of 7"));
    }
}
