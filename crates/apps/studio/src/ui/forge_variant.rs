//! The Forge map variant document (`Doc::Forge`,
//! docs/apps/studio/studio-flow.md, "Forge variants and items"): one
//! column that fits the Inspector. The header identifies the map and variant,
//! with save, export and Forge play routes. A searchable placement list,
//! selected properties and the palette use the same document actions as the API. The
//! fields the variant writes of the selected thing are typed controls: a
//! switch, a number, a row of numbers, a text box for a text. A number
//! sets the field when the control is let go ([`ForgeAction::Set`]); the
//! header's Undo, Redo and Save act on the document (`app::forge_variants`).
use crate::ui::kit::words;
use crate::app::shortcuts::Command;
use crate::ui::kit::tips::{self, Bound};
use std::collections::{BTreeMap, HashMap};

use dear_imgui_rs::Ui;
use forge_doc::Value as FieldValue;

use super::forge_palette::Palette;
use super::map_list::MapListUi;
use crate::app::forge_variants::{
    ForgeAction, Open, Origin, Thing, target_text, things, value_from_text, value_text,
};
use crate::app::{Action, App, Doc};
use crate::theme::{self, icon};
use crate::viewport::Gpu;

/// A number control edited and not yet let go.
struct Pending {
    key: String,
    target: String,
    field: String,
    like: FieldValue,
}

/// One map's rows of the Open variant dialog: (asset, name, what it is).
type Group = (String, Vec<(String, String, String)>);

/// The window's UI-only state.
#[derive(Default)]
pub struct ForgeVariantUi {
    /// The variant the drafts are of.
    shown: Option<String>,
    /// A text field's box by `<target>/<field>`: the value's text when the
    /// box was filled, and what the box holds. A value changed elsewhere
    /// (an undo, the API) fills the box again.
    drafts: HashMap<String, (String, String)>,
    /// A number field's control by `<target>/<field>`: the numbers when it
    /// was filled, and what it holds.
    numbers: HashMap<String, (Vec<f32>, Vec<f32>)>,
    /// The number control being edited; it sets the field when no control
    /// is held.
    pending: Option<Pending>,
    /// Why the last text was not a value.
    error: Option<String>,
    /// The Open variant dialog's search and the rows it last read, by map.
    query: String,
    placement_query: String,
    listed: Option<Vec<Group>>,
}

/// A thing's row: what it places, its block and where it comes from.
pub(crate) fn row_label(thing: &Thing) -> String {
    let item = thing.item().map_or_else(
        || thing.block.name().to_owned(),
        |tag| {
            let leaf = forge::palette::tag_label(&tag);
            format!("{leaf}  {}", thing.block.name())
        },
    );
    let origin = match (thing.added(), thing.removed) {
        (true, _) => "added",
        (false, true) => "removed from the map",
        (false, false) => "the map's own, edited",
    };
    format!("{item}  [{origin}]  {} fields", thing.fields.len())
}

/// Match all search words against the entry identity and its full tag path.
fn placement_matches(thing: &Thing, query: &str) -> bool {
    let path = thing.item().map(|tag| tag.path).unwrap_or_default();
    let haystack = format!("{} {} {}", row_label(thing), target_text(thing.target), path)
        .to_lowercase().replace('/', "\\");
    query.to_lowercase().replace('/', "\\").split_whitespace().all(|word| haystack.contains(word))
}

const OPEN_POPUP: &str = "Open a Forge variant###forge-open-dialog";

/// A dim line cut to the column, whole in its tooltip when it was cut.
fn dim_line(ui: &Ui, text: &str) {
    let shown = crate::ui::kit::overlay::fit_text(ui, text, ui.content_region_avail()[0]);
    words::muted(ui, &shown);
    if shown != text {
        tips::says(ui, crate::ui::kit::tips::tooltip(text));
    }
}

/// What the header says of the open variant.
struct Head {
    title: String,
    map: String,
    author: String,
    package: Option<String>,
    things: usize,
    dirty: bool,
    can_save: bool,
    file: String,
}

/// The variant's own controls: its name and where it is saved, Save, Open
/// variant, Export and the mode's switch, each row cut to the column.
/// Whether Open variant was clicked.
fn header(ui: &Ui, app: &App, head: &Head, actions: &mut Vec<Action>) -> bool {
    let width = ui.content_region_avail()[0];
    words::body(ui, crate::ui::kit::overlay::fit_text(ui, &format!("{} {}", icon::MAP, head.title), width));
    let mut by = String::new();
    if !head.author.is_empty() {
        by = format!(" by {}", head.author);
    }
    dim_line(
        ui,
        &format!(
            "Map variant of {}{by}, {} things{}",
            head.map,
            head.things,
            if head.dirty { ", unsaved edits" } else { "" }
        ),
    );
    dim_line(
        ui,
        &match &head.package {
            Some(package) => format!("A map-variant item of {package}"),
            None => "Saved in the game; Save adds it to the edit target".to_owned(),
        },
    );
    crate::ui::kit::bar::action_group(ui, |row| {
        if row.action_off("Save", "forge-save", (!head.can_save).then_some("No edits since it was opened or saved")) {
            actions.push(Action::Forge(ForgeAction::Save));
        }
        tips::says_key(row.ui(), "Writes the variant into the package your edits go to", Bound::Shell(Command::Save));
        let pick = picker(row, "Open variant", "forge-open");
        tips::says(row.ui(), "Another Forge variant, of this map or any other");
        if picker(row, "Export", "forge-export") {
            let name = format!("{}.{}", head.file, forge::files::variants::VARIANT_EXT);
            let picked = crate::ui::file_dialog::FileDialog::new()
                .set_title("Export the map variant")
                .add_filter("Map variant", &[forge::files::variants::VARIANT_EXT])
                .set_file_name(name)
                .save_file();
            if let Some(path) = picked {
                actions.push(Action::Forge(ForgeAction::Export(path)));
            }
        }
        tips::says(row.ui(), "Write the variant file to a path of your choice");
        let on = app.forge_mode_on();
        let width = crate::ui::kit::button::switch_width(row.ui(), "Forge mode");
        if row.item(width, |ui| crate::ui::kit::button::switch(ui, "Forge mode", "forge-mode-switch", on)) {
            actions.push(if on { Action::LeaveForge } else { Action::OpenForge });
        }
        tips::says(row.ui(), "On: the World edits this variant over the level, never the level itself");
        pick
    })
}

/// A [`crate::ui::kit::button::picker`] in an action row.
fn picker(row: &mut crate::ui::kit::bar::ActionGroup, text: &str, id: &str) -> bool {
    let label = format!("{text}{}", crate::theme::ELLIPSIS);
    let width = crate::ui::kit::bar::action_width(row.ui(), &label, crate::ui::kit::button::ButtonKind::Ghost);
    row.item(width, |ui| crate::ui::kit::button::picker(ui, text, id)) // tip: the caller's
}

/// The Open variant dialog: a searchable list of the variants of every
/// map, a caption a map, a row a variant. It is up while
/// `forge_variants.picker` is (`forge.variant.picker`).
fn picker_dialog(ui: &Ui, app: &mut App, st: &mut ForgeVariantUi, actions: &mut Vec<Action>) {
    let mut want = app.forge_variants.picker;
    if want && !ui.is_popup_open(OPEN_POPUP) {
        st.query.clear();
        st.listed = None;
    }
    crate::ui::kit::dialog::Dialog::new(OPEN_POPUP).lead("Choose a Forge variant to edit.").show(ui, &mut want, |d| {
        use crate::ui::kit::button::{Button, Tone};
        use crate::ui::kit::dialog::Foot;
        let picked = d.body(|| {
            if d.search("forge-open-search", "Search variants", &mut st.query) {
                st.listed = None;
                d.select(0);
            }
            let groups = st.listed.get_or_insert_with(|| {
                let mut by_map: BTreeMap<String, Vec<(String, String, String)>> = BTreeMap::new();
                let rows = app
                    .forge_variant_list(&st.query, 200)
                    .ok()
                    .and_then(|v| v["rows"].as_array().cloned())
                    .unwrap_or_default();
                for r in rows.iter().filter(|r| r["editable"].as_bool().unwrap_or(false)) {
                    let Some(asset) = r["asset"].as_str() else { continue };
                    let what = match (r["package"].as_str(), r["source"].as_str()) {
                        (Some(package), _) => format!("Item of {package}"),
                        (None, Some("saved")) => "Saved in the game".to_owned(),
                        (None, Some(source)) => source.to_owned(),
                        (None, None) => String::new(),
                    };
                    by_map
                        .entry(r["map"].as_str().unwrap_or("").to_owned())
                        .or_default()
                        .push((asset.to_owned(), r["name"].as_str().unwrap_or("").to_owned(), what));
                }
                by_map.into_iter().collect()
            });
            if groups.is_empty() {
                crate::ui::states::empty(ui, "No Forge variant matches");
            }
            let rows = groups.iter().flat_map(|(map, rows)| rows.iter().map(move |row| (map, row))).collect::<Vec<_>>();
            let mut selected = d.selection(rows.len());
            d.list("##forge-open-list", rows.len(), false, || {
                for (i, (map, (asset, name, what))) in rows.iter().enumerate() {
                    let row = crate::ui::kit::row::Row::new(asset, name).note(map).does(what);
                    if d.pick(row, i == selected) {
                        selected = i;
                    }
                }
            });
            d.select(selected);
            rows.get(selected).map(|(_, row)| row.0.clone())
        });
        let open = Button::new("forge-open-ok", "Open", "Opens the selected variant").tone(Tone::Primary).off(picked.is_none().then_some("Choose a variant"));
        let close = Button::new("forge-open-close", "Cancel", "Leaves the open variant as it is");
        match d.buttons(&[(Foot::Does, open), (Foot::Leaves, close)]) {
            Some(Foot::Does) => {
                actions.push(Action::OpenAsset { asset: picked.unwrap(), map: None });
                true
            }
            hit => hit.is_some(),
        }
    });
    app.forge_variants.picker = want;
}

/// The own game in Forge, under the header: what its `forge.things` last
/// said and a refresh, or the start that makes the document drive it
/// (docs/apps/studio/game-view.md, "Forge in the own game").
fn live(ui: &Ui, app: &App, actions: &mut Vec<Action>) {
    let state = &app.forge_variants.live;
    if app.forge_game() {
        let listed = state.things.as_ref().map_or_else(
            || "reading its things".to_owned(),
            |t| format!("{} things, {} changed", t.len(), state.changed()),
        );
        let room = ui.content_region_avail()[0] - 32.0;
        let status = crate::ui::kit::overlay::fit_text(ui, &format!("Own game in Forge: {listed}"), room);
        crate::ui::kit::bar::action_group(ui, |row| {
            row.item(ui.calc_text_size(&status)[0], |ui| words::muted(ui, status));
            if row.ghost(icon::ROTATE, "forge-live-refresh") {
                actions.push(Action::Forge(ForgeAction::Refresh));
            }
            tips::says(ui, "Read the game's things again");
        });
    } else if tips::told(ui, crate::ui::kit::button::ghost(ui, &format!("{} Start in Forge", icon::MAP), "forge-live-start"), "Runs the map in the game's Forge, where edits here show at once") {
        actions.push(Action::Forge(ForgeAction::Play));
    }
    if let Some(e) = &state.error {
        crate::ui::states::failed(ui, "The game's Forge session did not take that", e);
    }
}

/// The variant's upload to Live, under the header. Who is signed in, and
/// the sign-in itself, are **Tools > Live account** (`ui::shell::account`); signed
/// out this says so and opens it ([`crate::app::live_account`]).
fn live_account(ui: &Ui, app: &App, actions: &mut Vec<Action>) {
    let off = app.live_account.busy().then_some("Live is busy with the last request");
    match app.shown_gamertag() {
        Some(_) => {
            crate::ui::kit::bar::action_group(ui, |row| {
                if row.action_off("Preview", "forge-live-preview", off) {
                    actions.push(Action::Forge(ForgeAction::Preview));
                }
                tips::says(row.ui(), "Render the view as this variant's picture on Live");
                if row.action_off("Upload to Live", "forge-live-upload", off) {
                    actions.push(Action::Forge(ForgeAction::Upload {
                        preview: app.live_account.preview.as_ref().map(|p| p.display().to_string()),
                    }));
                }
                tips::says(row.ui(), "Put this variant in your Live account's list");
            });
            if let Some(path) = &app.live_account.preview {
                dim_line(
                    ui,
                    &format!(
                        "Picture: {}",
                        path.file_name().map_or_else(String::new, |n| n.to_string_lossy().into_owned())
                    ),
                );
            }
        }
        None => {
            if crate::ui::kit::button::ghost(ui, "Sign in to Live", "forge-live-sign-in") {
                actions.push(Action::Live(crate::app::live_account::LiveAction::Menu));
            }
            tips::says(ui, "Upload to Live needs a sign-in: open the Live menu in the bar");
        }
    }
    match &app.live_account.note {
        Some(Ok(line)) => dim_line(ui, line),
        Some(Err(line)) => crate::ui::states::failed(ui, "Live did not take that", line),
        None => {}
    }
}

/// The first letter of `text` in capitals.
fn capital(text: &str) -> String {
    let mut chars = text.chars();
    chars.next().map_or_else(String::new, |c| c.to_uppercase().chain(chars).collect())
}

/// A small bar: `used` of `limit`, in the warning ink near the limit and
/// the error ink past it.
fn bar(ui: &Ui, label: &str, used: u64, limit: u64) {
    let fraction = if limit == 0 { 0.0 } else { used as f32 / limit as f32 };
    words::muted(ui, label);
    let colour = if used > limit {
        theme::ERROR
    } else if fraction > 0.8 {
        theme::WARN
    } else {
        theme::OK
    };
    crate::ui::kit::feedback::progress_labelled(
        ui, [ui.content_region_avail()[0], 12.0], Some(fraction), colour, &format!("{used} of {limit}"),
    );
}

/// The folded Budget: a bar for each category the variant or the map puts
/// something in, from the game's own counts (`forge::budget_of`). The full
/// limits are `forge.budget`.
fn budget_fold(ui: &Ui, app: &App, open: &Open) {
    if !crate::ui::kit::disclosure::fold(ui, "Budget##forge-budget", false) {
        return;
    }
    let b = crate::app::forge_mode::budget(&open.doc);
    let mut rows: Vec<(String, u64, u64)> = Vec::new();
    if b.ops > 0 {
        rows.push(("Edits".to_owned(), b.ops as u64, b.max_ops as u64));
    }
    if b.adds > 0 {
        rows.push(("Added".to_owned(), b.adds as u64, b.max_adds as u64));
    }
    for (block, left) in app.forge_blocks() {
        let used = u64::from(left.limit).saturating_sub(u64::from(left.left));
        if used > 0 {
            let (_, plural) = forge::noun(block);
            rows.push((capital(plural), used, u64::from(left.limit)));
        }
    }
    if let Some((used, limit)) = app.forge_variants.live.pool.filter(|_| app.forge_game()) {
        rows.push(("Object pool".to_owned(), used as u64, limit as u64));
    }
    if rows.is_empty() {
        words::muted(ui, "Nothing is in use yet.");
    }
    for (label, used, limit) in rows {
        bar(ui, &label, used, limit);
    }
}

/// What is picked in the World, in Forge mode: its properties.
fn selected_block(ui: &Ui, app: &App, open: &Open, actions: &mut Vec<Action>) {
    if !app.forge_mode_on() {
        return;
    }
    if let Some((block, index)) = app.session.selected() {
        let target = crate::app::forge_variants::target_text(forge_doc::Endpoint::base(block, index as u32));
        // Named as the inspector names it: `Teleporter destination ·
        // Netgame flags #0`, never the block's code name.
        let named = match app.session.scenario() {
            Some(s) => {
                let t = crate::app::props::title(s, block, index);
                format!("{} · {}", t.name, t.detail)
            }
            None => format!("{} #{index}", block.name()),
        };
        crate::ui::kit::words::note(ui, &format!("Selected in the World: {named}"), None);
        properties(ui, &open.doc, block, &target, actions);
    }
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
fn field_control(ui: &Ui, st: &mut ForgeVariantUi, target: &str, field: &str, value: &FieldValue, actions: &mut Vec<Action>) {
    let key = format!("{target}/{field}");
    let id = format!("forge-field-{key}");
    let width = ui.content_region_avail()[0];
    if let FieldValue::Bool(on) = value {
        if tips::told(ui, crate::ui::kit::button::switch(ui, field, &id, *on), "Turns this property of the picked piece on or off") {
            actions.push(Action::Forge(ForgeAction::Set {
                target: target.to_owned(),
                field: field.to_owned(),
                value: FieldValue::Bool(!*on),
            }));
        }
        return;
    }
    words::muted(ui, crate::ui::kit::overlay::fit_text(ui, field, width));
    if let Some(now) = numbers_of(value) {
        let entry = st.numbers.entry(key.clone()).or_insert_with(|| (now.clone(), now.clone()));
        if entry.0 != now {
            *entry = (now.clone(), now.clone());
        }
        let changed = match value {
            FieldValue::Int(_) => {
                let mut i = entry.1[0] as i64;
                let changed = tips::told(ui, crate::ui::kit::number::number_i64(ui, &id, &mut i, width, 0.2, -1_000_000_000, 1_000_000_000), format!("{field}: drag, or type a whole number"));
                entry.1[0] = i as f32;
                changed
            }
            FieldValue::Float(_) => tips::told(ui, crate::ui::kit::number::number_f32(ui, &id, &mut entry.1[0], width, 0.05, 3), format!("{field}: drag, or type a number")),
            _ => tips::told(ui, crate::ui::kit::number::number_row_f32(ui, &id, &mut entry.1, width, 0.05, 3, true), format!("{field}: drag a number, or type it")),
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
            crate::ui::kit::field::TextField::new(&id, crate::ui::kit::tips::Tip::new(field, "Type a value to store for this field"), "", width).show(ui, &mut draft.1);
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
            words::body(ui, crate::ui::kit::overlay::fit_text(ui, &leaf, width));
            if let Some(tag) = tag {
                tips::says(ui, crate::ui::kit::tips::tooltip(&format!("{}: {}", tag.group, tag.path)));
            }
        }
        _ => {}
    }
}

/// Set the field of the number control that was let go: its numbers as
/// text, read back as a value of the field's type.
fn commit_pending(ui: &Ui, app: &App, st: &mut ForgeVariantUi, actions: &mut Vec<Action>) {
    if st.pending.is_none() || ui.is_any_item_active() {
        return;
    }
    let Some(p) = st.pending.take() else { return };
    let Some((_, held)) = st.numbers.get(&p.key) else { return };
    let text = held.iter().map(|n| n.to_string()).collect::<Vec<_>>().join(", ");
    match value_from_text(&p.like, &text) {
        // With the own game in Forge a new position is a move, which the
        // game is sent.
        Ok(FieldValue::Vec3(at)) if p.field == "position" && app.forge_game() => {
            st.error = None;
            actions.push(Action::Forge(ForgeAction::Move { target: p.target, at: at.map(|f| f.get()) }));
        }
        Ok(value) => {
            st.error = None;
            actions.push(Action::Forge(ForgeAction::Set { target: p.target, field: p.field, value }));
        }
        Err(e) => st.error = Some(format!("{}: {e}", p.field)),
    }
}

/// The properties of an entry that has any, as chips and switches: a
/// spawner's team, spare clips and place at start, a starting point's
/// weight, an object's game types.
pub(crate) fn properties(
    ui: &Ui,
    doc: &forge_doc::ForgeDoc,
    block: forge_doc::BlockKind,
    target: &str,
    actions: &mut Vec<Action>,
) {
    use crate::app::forge_variants::{parse_target, props};
    use forge_doc::{BlockKind, OBJECT_BLOCKS, Property, SpawnWeight, games::{ENGINES, GameSet}};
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
            words::muted(ui, "Game types");
            let set_now = now.games.unwrap_or(GameSet::ALL);
            crate::ui::kit::bar::action_group(ui, |row| {
                for (index, name) in ENGINES {
                    let width = crate::ui::kit::button::filter_chip_width(row.ui(), None, name);
                    let on = set_now.has(index);
                    if row.item(width, |ui| tips::told(ui, crate::ui::kit::button::filter_chip(ui, None, name, &format!("forge-prop-game-{target}-{index}"), on), "Uses the piece in this game type")) {
                        let mut engines = set_now.engines();
                        if on {
                            engines.retain(|e| *e != index);
                        } else {
                            engines.push(index);
                        }
                        let next = GameSet::of(&engines);
                        if !next.is_empty() {
                            set(Property::Games((next != GameSet::ALL).then_some(next)));
                        }
                    }
                }
            });
        }
        _ => {}
    }
}

/// Turn an entry a step either way: a rotation of its own.
fn turn(row: &mut crate::ui::kit::bar::ActionGroup, thing: &Thing, target: &str, actions: &mut Vec<Action>) {
    use crate::app::forge_variants::rotation_field;
    const STEP: f32 = std::f32::consts::PI / 12.0;
    let (field, _) = rotation_field(thing.block);
    let now = thing
        .fields
        .iter()
        .find(|(name, _)| name == field)
        .map(|(_, v)| match v {
            FieldValue::Float(f) => [f.get(), 0.0, 0.0],
            FieldValue::Vec3(v) => v.map(|f| f.get()),
            _ => [0.0; 3],
        })
        .unwrap_or([0.0; 3]);
    for (label, sign) in [("Turn left", -1.0), ("Turn right", 1.0)] {
        if row.ghost(label, &format!("forge-turn-{sign}-{target}")) {
            let mut ypr = now;
            ypr[0] += sign * STEP;
            actions.push(Action::Forge(ForgeAction::Rotate { target: target.to_owned(), ypr }));
        }
        tips::says(row.ui(), "Turn the entry by 15 degrees");
    }
}

/// The column, when the front document is a Forge map variant: the header,
/// the budget, the palette and the things, in the Inspector's width.
pub(super) fn window(
    ui: &Ui,
    app: &mut App,
    st: &mut ForgeVariantUi,
    actions: &mut Vec<Action>,
    palette: &mut Palette,
    gpu: &mut Gpu<'_>,
    pictures: &mut MapListUi,
) {
    if app.front_doc() != Some(Doc::Forge) || app.tool != app.doc_tool(Doc::Forge) {
        return;
    }
    let Some(open) = &app.forge_variants.open else {
        return;
    };
    let asset = open.asset();
    if st.shown.as_deref() != Some(asset.as_str()) {
        *st = ForgeVariantUi {
            shown: Some(asset),
            ..ForgeVariantUi::default()
        };
    }
    let rows = things(&open.doc);
    let head = Head {
        title: open.doc.title.clone(),
        map: open.map.clone(),
        author: open.doc.author.clone(),
        package: open.package().map(|p| p.to_string()),
        things: rows.len(),
        dirty: open.dirty(),
        can_save: open.dirty() || open.origin == Origin::Store,
        file: open.file.clone(),
    };
    super::frame::pane(ui.window("Forge variant###forge-variant"), dear_imgui_rs::WindowFlags::empty())
        .build(|| {
            if let Some(e) = &st.error {
                crate::ui::states::failed(ui, "The variant was not changed", e);
            }
            if header(ui, app, &head, actions) {
                app.forge_variants.picker = true;
            }
            picker_dialog(ui, app, st, actions);
            live(ui, app, actions);
            if crate::ui::kit::disclosure::fold(ui, "Live upload##forge-live", false) {
                live_account(ui, app, actions);
            }
            if let Some(open) = &app.forge_variants.open {
                match forge_doc::play_form(&open.doc).check_variant() {
                    Ok(()) => dim_line(ui, "Variant checks passed for save and export."),
                    Err(e) => crate::ui::states::failed(ui, "Variant check", e.to_string()),
                }
            }
            if let Some(open) = &app.forge_variants.open {
                budget_fold(ui, app, open);
                selected_block(ui, app, open, actions);
            }
            let Some(open) = &app.forge_variants.open else { return };
            if crate::ui::kit::disclosure::fold_count(ui, "Placements", rows.len(), true) {
                let width = ui.content_region_avail()[0];
                crate::ui::kit::field::Search::new("forge-placement-search", "Find a placement", width).show(ui, &mut st.placement_query, &mut false).0;
                let visible: Vec<_> = rows.iter().filter(|thing| placement_matches(thing, &st.placement_query)).collect();
                if visible.is_empty() {
                    words::muted(ui, if rows.is_empty() { "This variant places and edits nothing." } else { "No placements match." });
                }
                crate::ui::kit::pane::window::bounded(ui, "##forge-placement-list", width, crate::ui::kit::tokens::density::row_h(), visible.len(), 6, || {
                    for thing in &visible {
                        let target = target_text(thing.target);
                        let focused = open.selected.as_deref() == Some(target.as_str());
                        let selected = focused || open.selection.contains(&target);
                        let line = crate::ui::kit::overlay::fit_text(ui, &row_label(thing), ui.content_region_avail()[0]);
                        if crate::ui::kit::row::list_row(ui, &format!("{line}##forge-thing-{target}"), selected) {
                            actions.push(Action::Forge(if ui.io().key_ctrl() || ui.io().key_super() {
                                ForgeAction::ToggleSelection(target.clone())
                            } else {
                                ForgeAction::Select((!focused || !open.selection.is_empty()).then(|| target.clone()))
                            }));
                        }
                        tips::says(ui, crate::ui::kit::tips::tooltip(&row_label(thing)));
                    }
                });
                if let Some(thing) = rows.iter().find(|thing| open.selected.as_deref() == Some(target_text(thing.target).as_str())) {
                    let target = target_text(thing.target);
                    crate::ui::kit::words::section(ui, "Selected placement");
                    dim_line(ui, &row_label(thing));
                    if let Some(piece) = &thing.piece {
                        tips::says(ui, crate::ui::kit::tips::tooltip(piece));
                    }
                    ui.indent();
                    for (field, value) in &thing.fields {
                        field_control(ui, st, &target, field, value, actions);
                    }
                    if thing.fields.is_empty() {
                        dim_line(ui, "The variant writes no field of this entry.");
                    }
                    for note in &thing.notes {
                        dim_line(ui, note);
                    }
                    if !thing.removed {
                        properties(ui, &open.doc, thing.block, &target, actions);
                        crate::ui::kit::bar::action_group(ui, |row| {
                            turn(row, thing, &target, actions);
                            if tips::told(row.ui(), row.ghost("Delete", &format!("forge-delete-{target}")), "Takes the piece out of the variant") {
                                actions.push(Action::Forge(ForgeAction::Delete { target: target.clone() }));
                            }
                        });
                    }
                    ui.unindent();
                }
            }
            commit_pending(ui, app, st, actions);
            if crate::ui::kit::disclosure::fold(ui, "Add placement##forge-palette-fold", true) {
                palette.inline(ui, app, gpu, pictures);
            }
        });
}

#[cfg(test)]
mod tests {
    use super::*;
    use forge_doc::{BlockKind, Endpoint, OpId, TagKey, Value};

    #[test]
    fn a_row_names_what_it_places_its_block_and_where_it_comes_from() {
        let mut thing = Thing {
            target: Endpoint::Added(OpId(1)),
            block: BlockKind::Crates,
            removed: false,
            fields: vec![(
                "palette index".to_owned(),
                Value::Tag(Some(TagKey {
                    group: "bloc".into(),
                    path: "objects\\invented\\crate".into(),
                })),
            )],
            notes: Vec::new(),
            piece: None,
        };
        assert!(placement_matches(&thing, "invented/crate added"));
        assert!(!placement_matches(&thing, "barrel"));
        let block = BlockKind::Crates.name();
        assert_eq!(row_label(&thing), format!("Crate  {block}  [added]  1 fields"));
        let piece = forge::PieceDef::barrier();
        thing.piece = Some(piece.name());
        assert!(row_label(&thing).starts_with(&forge::palette::piece_name(&piece)));
        assert!(placement_matches(&thing, &piece.name()));
        thing.piece = None;
        thing.target = Endpoint::base(BlockKind::Crates, 4);
        thing.fields.clear();
        thing.removed = true;
        assert_eq!(row_label(&thing), format!("{block}  [removed from the map]  0 fields"));
    }
}
