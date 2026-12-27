//! The playlist (hopper) tool's windows: the file and its 16 playlists
//! (the outliner's place), the shown playlist's entries (the centre) and
//! its presets, variant files and raw fields (the inspector). Edits to the
//! working copy go through `HopperSession::edit_with` (one undo step per
//! change, a run of typing or dragging in one field is one step); file
//! commands go back to [`App`] as [`Action`]s.
//!
//! Commands are icons (a file strip over the list, a tool strip on each
//! entry), the playlists are painted rows with a size bar, an entry's
//! weight is a bar and its chance a share bar, and an unused slot offers
//! its kinds as tiles. The raw fields at the foot of the inspector keep
//! their number boxes: they are the file's bytes, as the tag's Tag data page
//! is (docs/apps/studio/design-standards.md, "Rule 1").

use crate::ui::controls::{self, Mark, ToolItem};
use std::hash::{Hash, Hasher};
use std::path::PathBuf;

use dear_imgui_rs::{TableColumnFlags, TableColumnWidth, TableFlags, Ui};
use editor_core::map_groups::MapGroup;
use hopper_edit::choices::{Choice, variant_label};
use hopper_edit::map_variants::{self, MapVariantChoice};
use hopper_edit::model::{self, EditHopper, EditRecord, MAX_WEIGHT};
use hopper_edit::presets::{self, PRESETS};
use hopper_edit::{EditView, Format};
use live_proto::hopper::{HOPPERS, MAX_DESCRIPTION, MAX_NAME, MAX_RECORDS, MAX_STRING, MAX_TITLE, defaults};
use variants::GameVariant;

use crate::app::{Action, App, PlaylistEdit, playlist_variants};
use crate::app::panel_state::{Fix, Panel, State};
use crate::ui::states;
use crate::theme::{self, Fonts, icon};

/// The playlist tool's own UI state.
#[derive(Default)]
pub struct PlaylistsUi {
    /// The typed `.h2variant` path.
    variant_path: String,
    /// Where Save writes (`App::playlist_save_place`), by the target and
    /// file it was read for.
    save_place: Option<(String, Result<crate::app::PlaylistPlace, String>)>,
}

/// Hopper types as the game sorts them (live-proto `HopperType`).
const TYPES: [(u32, &str); 5] = [
    (1, "1 - unranked free for all"),
    (2, "2 - ranked free for all"),
    (3, "3 - unranked teams"),
    (4, "4 - ranked teams"),
    (5, "5 - clan match"),
];
const STATUSES: [(u32, &str); 3] = [(0, "0 - not loaded"), (1, "1 - ok"), (2, "2 - error")];

fn key(parts: impl Hash) -> u64 {
    let mut h = std::collections::hash_map::DefaultHasher::new();
    ("studio-playlists", parts).hash(&mut h);
    h.finish()
}

fn clip(s: &mut String, max: usize) {
    if s.chars().count() > max {
        *s = model::clip(s, max);
    }
}

/// A playlist's row text: its title, and a removed one keeps its name
/// beside what happens to it, so the list still says which it was.
fn title_of(h: &EditHopper) -> String {
    let named = [&h.title, &h.name].into_iter().find(|t| !t.is_empty());
    if h.clear {
        match named {
            Some(name) => format!("{name} \u{b7} removed on save"),
            None => "(removed on save)".to_owned(),
        }
    } else if model::is_unused(h) {
        "(unused)".to_owned()
    } else {
        named.cloned().unwrap_or_else(|| "(untitled)".to_owned())
    }
}

/// The file commands, where the file was read and where Save writes it,
/// and the 16 playlists.
pub fn list(ui: &Ui, app: &mut App, st: &mut PlaylistsUi, fonts: &Fonts, dialogs: bool, actions: &mut Vec<Action>) {
    let file = [
        ToolItem::new(Mark::Font(icon::PLUS), "playlist-new", "A blank file: every playlist empty"),
        ToolItem::new(
            Mark::Font(icon::SPARKLES),
            "playlist-default",
            "The default lineup a Live server serves before a file is published",
        ),
        ToolItem::new(
            Mark::Font(icon::FOLDER_OPEN),
            "playlist-open",
            "Open a multiplayer_hopper.dat: the file a console caches or Live serves",
        ),
    ];
    match controls::icon_toolbar(ui, &[file.as_slice()]) {
        Some((_, 0)) => actions.push(Action::NewHopper),
        Some((_, 1)) => actions.push(Action::NewDefaultHopper),
        Some((_, 2)) => {
            if let Some(p) = open_dialog(dialogs) {
                actions.push(Action::OpenHopper(p));
            }
        }
        _ => {}
    }
    if !states::panel(ui, app, Panel::PlaylistList) {
        return;
    }
    let form = app
        .hoppers
        .format()
        .map(Format::describe)
        .unwrap_or_default();
    let opened = match app.hoppers.path() {
        Some(p) => format!("{} {}", icon::FILE, p.display()),
        None => format!("{} Not saved yet", icon::FILE),
    };
    controls::note(ui, &opened, None);
    // How the file is stored is a detail of the name, on its hover.
    if !form.is_empty() {
        ui.set_item_tooltip(format!("Stored as a {form}: Save writes it back the same way"));
    }
    // Where Save writes: the one place `App::save_playlist_item` writes,
    // read again only when the target or the file changes (it reads the
    // packages).
    let key = format!("{:?}|{:?}", app.edit_target(), app.hoppers.path());
    if st.save_place.as_ref().is_none_or(|(k, _)| *k != key) {
        st.save_place = Some((key, app.playlist_save_place()));
    }
    let label = crate::app::patch_store::package_label;
    let save = match st.save_place.as_ref().map(|(_, p)| p) {
        Some(Ok(p)) if p.own || app.hoppers.path().is_none() => format!("Save: {} in {}", p.file, label(&p.package)),
        Some(Ok(p)) => format!("Save copy to: {} in {}", p.file, label(&p.package)),
        Some(Err(why)) => format!("Save: {why}"),
        None => String::new(),
    };
    controls::note(ui, &save, None);
    ui.separator();
    let f = ui.push_font(fonts.bold);
    ui.text("Playlists");
    f.pop();
    let Some(hoppers) = app.hoppers.hoppers() else {
        return;
    };
    let errors = app.hoppers.errors();
    let mut pick = None;
    theme::panel_body(ui, "##playlist-list", || {
        for h in hoppers {
            let bad = errors
                .iter()
                .any(|e| e.starts_with(&format!("Playlist {}:", h.index + 1)));
            if playlist_row(ui, h, app.hopper_selected == h.index, bad) {
                pick = Some(h.index);
            }
            // The whole title first: a narrow list cuts it short.
            if model::is_unused(h) {
                ui.set_item_tooltip(title_of(h));
            } else {
                crate::ui::controls::tooltip_data(ui, &[
                    title_of(h).to_string(),
                    format!("{}, {} entr{}", type_name(h.hopper_type), h.records.len(), if h.records.len() == 1 { "y" } else { "ies" }),
                ]);
            }
        }
    });
    if let Some(i) = pick {
        app.hopper_selected = i;
        app.hopper_preset = None;
    }
}

/// The share of the file's entry room `n` entries take, 0 to 1.
fn fill(n: usize) -> f32 {
    (n as f32 / MAX_RECORDS as f32).clamp(0.0, 1.0)
}

/// The bar's thickness: thick enough to compare two by eye.
const SHARE_BAR_H: f32 = 6.0;

/// A share `width` wide: a bar filled to `fraction`, then its number
/// (`shown`, `12.5%`) in a well at the right as wide as `widest`, so a
/// column of them lines up; `tip` is its tooltip.
fn share_bar(ui: &Ui, width: f32, fraction: f32, shown: &str, widest: &str, tip: &str) {
    let h = theme::CONTROL_H_COMPACT;
    ui.dummy([width, h]);
    let [x, y] = ui.item_rect_min();
    let well = ui.calc_text_size(widest)[0].max(ui.calc_text_size(shown)[0]);
    let track = (width - well - 6.0).max(8.0);
    let (top, bottom) = (y + ((h - SHARE_BAR_H) * 0.5).round(), y + ((h + SHARE_BAR_H) * 0.5).round());
    let dl = theme::paint();
    dl.add_rect([x, top], [x + track, bottom], theme::BG).rounding(theme::pill_r(SHARE_BAR_H)).filled(true).build();
    if fraction > 0.0 {
        let end = x + (track * fraction).max(2.0);
        dl.add_rect([x, top], [end.min(x + track), bottom], theme::faded(theme::ACCENT, 0.6)).rounding(theme::pill_r(SHARE_BAR_H)).filled(true).build();
    }
    let text_w = ui.calc_text_size(shown)[0];
    dl.add_text([x + width - text_w, y + ((h - ui.text_line_height()) * 0.5).round()], theme::DIM, shown);
    ui.set_item_tooltip(tip);
}

/// One playlist as a painted row: its number, its title and, when it has
/// entries, how full it is; a mark where the file's check names it.
/// Whether it was clicked.
fn playlist_row(ui: &Ui, h: &EditHopper, selected: bool, bad: bool) -> bool {
    let width = ui.content_region_avail()[0];
    let height = theme::control_h();
    let (clicked, hovered, held) = theme::press_box(ui, &format!("###hopper-{}", h.index), [width, height]);
    let [x, y] = ui.item_rect_min();
    let dl = theme::paint();
    theme::paint_face(&dl, [x, y], [x + width, y + height], theme::Face::Bare, theme::Press { selected, hovered, held });
    let unused = model::is_unused(h);
    let mut right = x + width - 8.0;
    if bad {
        controls::paint_mark(ui, &dl, Mark::Font(icon::ALERT), [right - 8.0, y + height * 0.5], theme::ERROR);
        right -= 22.0;
    }
    let name = title_of(h);
    let left = x + 34.0;
    // Its entries as a count, faint at the right: a number the title
    // keeps its room beside, where a bar with no key would crowd it.
    if !unused {
        let count = h.records.len().to_string();
        let w = theme::caption_width(ui, &count);
        theme::caption_text(ui, &dl, [right - w, y + ((height - theme::CAPTION_SIZE) * 0.5).round()], theme::FAINT, &count);
        right -= w + 8.0;
    }
    let number = format!("{:>2}", h.index + 1);
    theme::caption_text(ui, &dl, [x + 8.0, y + ((height - theme::CAPTION_SIZE) * 0.5).round()], theme::DIM, &number);
    let colour = if unused { theme::DIM } else { theme::TEXT };
    let title = theme::fit(ui, &name, (right - left).max(16.0));
    dl.add_text([left, y + ((height - ui.text_line_height()) * 0.5).round()], colour, &title);
    theme::nav_ring(ui);
    clicked
}

/// A hopper type's short name ("unranked teams"), from [`TYPES`].
fn type_name(t: u32) -> String {
    TYPES
        .iter()
        .find(|(v, _)| *v == t)
        .and_then(|(_, l)| l.split_once(" - "))
        .map_or_else(|| format!("type {t}"), |(_, name)| name.to_owned())
}

/// A small icon command on an entry row that is a chevron.
fn chevron_tool(ui: &Ui, id: &str, tip: &str, dir: theme::Chevron, off: Option<&str>) -> bool {
    let h = theme::control_h();
    let _grey = theme::off(ui, off);
    let (clicked, hovered, held) = theme::press_box(ui, &format!("###{id}"), [h, h]);
    let [x, y] = ui.item_rect_min();
    let dl = theme::paint();
    theme::paint_face(&dl, [x, y], [x + h, y + h], theme::Face::Bare, theme::Press { selected: false, hovered, held });
    let colour = if hovered || held { theme::TEXT } else { theme::DIM };
    theme::chevron_on(&dl, [x + h * 0.5, y + h * 0.5], dir, 8.0, colour);
    theme::nav_ring(ui);
    if off.is_none() {
        ui.set_item_tooltip(tip);
    }
    clicked && off.is_none()
}

pub fn open_dialog(dialogs: bool) -> Option<PathBuf> {
    if !dialogs {
        return None;
    }
    crate::ui::file_dialog::FileDialog::new()
        .set_title("Open a playlist file")
        .add_filter("Playlist file", &["dat"])
        .pick_file()
}

pub fn save_dialog(dialogs: bool, app: &App) -> Option<PathBuf> {
    if !dialogs {
        return None;
    }
    let name = app
        .hoppers
        .path()
        .and_then(|p| p.file_name())
        .map(|n| n.to_string_lossy().into_owned())
        .unwrap_or_else(|| "multiplayer_hopper.dat".into());
    crate::ui::file_dialog::FileDialog::new()
        .set_title("Export the playlist file")
        .add_filter("Playlist file", &["dat"])
        .set_file_name(name)
        .save_file()
}

/// What a frame's edit produced besides the working copy.
#[derive(Default)]
struct Frame {
    key: Option<u64>,
    /// A field's edit run ended: the next edit is a new undo step.
    seal: bool,
    error: Option<String>,
}

impl Frame {
    /// Notes a widget's change under `k`, and the end of its edit run.
    fn changed(&mut self, ui: &Ui, changed: bool, k: u64) {
        if changed {
            self.key = Some(k);
        }
        self.seal |= ui.is_item_deactivated_after_edit();
    }
}

/// The shown playlist: its text and its entries.
pub fn entries(ui: &Ui, app: &mut App, fonts: &Fonts, actions: &mut Vec<Action>) {
    if !states::panel(ui, app, Panel::PlaylistEntries) {
        return;
    }
    let sel = app.hopper_selected.min(HOPPERS - 1);
    let out = app.hoppers.edit_with(|hoppers, view| {
        let mut fr = Frame::default();
        let h = &mut hoppers[sel];
        let f = ui.push_font(fonts.title);
        ui.text(format!("{}  Playlist {}", icon::LAYERS, sel + 1));
        f.pop();
        if !model::is_unused(h) {
            ui.same_line_with_spacing(0.0, 12.0);
            controls::mark_badge(ui, Mark::Font(icon::USERS), &type_name(h.hopper_type), theme::ACCENT);
            ui.same_line_with_spacing(0.0, 8.0);
            let entries = format!("{}/{MAX_RECORDS}", h.records.len());
            share_bar(
                ui,
                120.0,
                fill(h.records.len()),
                &entries,
                &format!("{MAX_RECORDS}/{MAX_RECORDS}"),
                &format!("{} of {MAX_RECORDS} entries", h.records.len()),
            );
        }
        // An unused slot: pick a kind to make it a playlist (the
        // template's descriptor, which the raw fields cannot build).
        if model::is_unused(h) {
            // A removal is taken back here before anything else: the
            // starter tiles below would make a new playlist instead.
            if h.clear {
                ui.text_disabled(format!(
                    "{} is removed when the file is saved: its slot becomes unused.",
                    crate::app::commands::playlist_title(h)
                ));
                if controls::action(ui, "Undo removal", &format!("playlist-restore-{sel}")) {
                    actions.push(Action::EditPlaylist(PlaylistEdit::Restore { playlist: sel }));
                }
                ui.set_item_tooltip("Brings the playlist back as it was, its entries too");
                ui.text_disabled("Or make a new playlist in the slot:");
            } else {
                ui.text_disabled(
                    "This slot is unused: the game shows no playlist here. Make one of these kinds; it starts with that kind's rules and one entry.",
                );
            }
            let kinds = defaults::templates();
            let tiles: Vec<controls::Thumb> = kinds
                .iter()
                .map(|t| {
                    controls::Thumb::new(
                        format!("playlist-make-{}", t.playlist_id),
                        t.title,
                        format!("Make a {} playlist", t.title),
                    )
                })
                .collect();
            let picked = controls::thumbnail_grid(ui, &tiles, None, [96.0, 44.0], |dl, _, a, b| {
                dl.add_rect(a, b, theme::RAISED).rounding(theme::CONTAINER_R).filled(true).build();
                controls::paint_mark(ui, dl, Mark::Font(icon::USERS), [(a[0] + b[0]) * 0.5, (a[1] + b[1]) * 0.5], theme::DIM);
            });
            if let Some(t) = picked.and_then(|i| kinds.get(i)) {
                actions.push(Action::EditPlaylist(PlaylistEdit::Kind {
                    playlist: sel,
                    template: t.playlist_id,
                }));
            }
            let k = fr.key;
            return (fr, k);
        }
        ui.same_line_with_spacing(0.0, 12.0);
        let clear = ToolItem::new(
            Mark::Font(icon::TRASH),
            format!("playlist-clear-{sel}"),
            "Remove this playlist when the file is saved",
        );
        if controls::icon_tool(ui, &clear) {
            actions.push(Action::EditPlaylist(PlaylistEdit::Clear { playlist: sel }));
        }
        let label_w = 110.0;
        // Typed text goes into the working copy whole, also past the
        // file's room: the field shows its byte budget, says why Save
        // waits and offers the shortened text, and Save refuses it until
        // it fits. The keystrokes of one run merge under the field's key.
        let title = Bounded { id: "hopper-title", label: "Title", noun: "title", max: MAX_TITLE, empty: Some("Enter a playlist title: Save waits for one") };
        bounded_field(ui, &title, label_w, &mut h.title, &mut fr, key(("title", sel)));
        let description = Bounded { id: "hopper-description", label: "Description", noun: "description", max: MAX_DESCRIPTION, empty: None };
        bounded_field(ui, &description, label_w, &mut h.description, &mut fr, key(("description", sel)));
        ui.spacing();
        entries_table(ui, h, view, sel, &mut fr);
        let mut errors = model::errors(view.baseline, hoppers);
        errors.extend(map_variants::conflicts(view.base, hoppers));
        if !errors.is_empty() {
            ui.separator();
            for e in &errors {
                ui.text_colored(theme::ERROR, format!("{} {e}", icon::ALERT));
            }
        }
        ui.separator();
        ui.text_disabled(
            "To publish to a Live server, save the file and run \
             `h2 live hopper import <file>` on the server's machine.",
        );
        let k = fr.key;
        (fr, k)
    });
    if let Some(fr) = out {
        if fr.seal {
            app.hoppers.seal();
        }
        if let Some(e) = fr.error {
            app.error(e);
        }
    }
}

/// A text field of the playlist the file gives a fixed room in bytes.
struct Bounded {
    id: &'static str,
    label: &'static str,
    noun: &'static str,
    max: usize,
    /// What the field says while empty, when it must not be.
    empty: Option<&'static str>,
}

/// A [`Bounded`] field: the text as typed, `used/max` bytes beside it, and
/// under it, while it does not fit, why Save waits with a button that
/// shortens it to what fits (`model::clip`), or while it is empty and must
/// not be, what to enter.
fn bounded_field(ui: &Ui, f: &Bounded, label_w: f32, text: &mut String, fr: &mut Frame, k: u64) {
    ui.align_text_to_frame_padding();
    ui.text_disabled(f.label);
    ui.same_line_with_pos(label_w);
    let budget = format!("{}/{}", text.len(), f.max);
    let room = ui.calc_text_size(format!("{}/{}", f.max * 10, f.max))[0] + 12.0;
    ui.set_next_item_width((ui.content_region_avail()[0] - room).max(60.0));
    let mut typed = text.clone();
    let c = ui.input_text(format!("##{}", f.id), &mut typed).build();
    if c {
        *text = typed;
    }
    fr.changed(ui, c, k);
    ui.same_line();
    let over = text.len() > f.max;
    if over {
        ui.text_colored(theme::ERROR, &budget);
    } else {
        ui.text_disabled(&budget);
    }
    ui.set_item_tooltip(format!(
        "UTF-8 bytes used of the {} the file holds for the {}; some characters take two or more",
        f.max, f.noun
    ));
    if over {
        let cut = model::clip(text, f.max);
        controls::note(
            ui,
            &format!("{} Too long: the {} holds {} bytes, so Save waits until it is shorter.", icon::ALERT, f.noun, f.max),
            Some(theme::ERROR),
        );
        if controls::action(ui, &format!("Shorten to \"{cut}\""), &format!("{}-shorten", f.id)) {
            *text = cut;
            fr.key = Some(k);
            fr.seal = true;
        }
    } else if let Some(why) = f.empty.filter(|_| text.is_empty()) {
        controls::note(ui, &format!("{} {why}", icon::ALERT), Some(theme::ERROR));
    }
}

/// What a row's buttons asked for, applied after the table.
#[derive(Clone, Copy)]
enum RowOp {
    Up(usize),
    Down(usize),
    Copy(usize),
    Remove(usize),
}

/// The narrowest the Map and Game variant pickers are: a map name, and a
/// variant's name with its game type, still read whole.
const MAP_MIN: f32 = 130.0;
const VARIANT_MIN: f32 = 150.0;
/// The Weight column: the number alone, under its heading.
const WEIGHT_W: f32 = 56.0;
/// The Chance column: a bar and its share to one decimal (`100.0%`).
const CHANCE_W: f32 = 104.0;
const NUMBER_W: f32 = 24.0;

/// How the entries table lays out at `avail` points: the pickers side by
/// side, each at least its minimum and both sharing what is left, with
/// the row's four tools; or, below their combined minimum, the pickers
/// stacked in one column and the tools in one menu.
fn side_by_side(ui: &Ui, avail: f32) -> bool {
    let pad = 2.0 * ui.clone_style().cell_padding()[0];
    let fixed = NUMBER_W + WEIGHT_W + CHANCE_W + tools_width() + 6.0 * pad + 5.0;
    avail >= fixed + MAP_MIN + VARIANT_MIN
}

/// The row's tools side by side: up, down, duplicate, remove.
fn tools_width() -> f32 {
    4.0 * theme::control_h() + 3.0 * theme::SEGMENT_GAP
}

fn entries_table(
    ui: &Ui,
    h: &mut EditHopper,
    view: &EditView<'_>,
    sel: usize,
    fr: &mut Frame,
) {
    let chances = model::chances(h);
    let n = h.records.len();
    let mut op = None;
    let mut weight = None;
    let mut add = false;
    let mut pick: Option<(usize, GameVariant)> = None;
    let mut map_pick = None;
    let wide = side_by_side(ui, ui.content_region_avail()[0]);
    // Measured widths, not ones a drag kept: no column can be dragged
    // under its minimum (design review #1).
    let flags = TableFlags::ROW_BG | TableFlags::BORDERS_INNER_V;
    let (id, columns) = if wide { ("##entries", 6) } else { ("##entries-stacked", 5) };
    if let Some(_t) = ui.begin_table_with_flags(id, columns, flags) {
        let col = |name: &str, width: TableColumnWidth| {
            ui.table_setup_column(name, TableColumnFlags::NONE, Some(width));
        };
        col("#", TableColumnWidth::Fixed(NUMBER_W));
        if wide {
            col("Map", TableColumnWidth::Stretch(MAP_MIN));
            col("Game variant", TableColumnWidth::Stretch(VARIANT_MIN));
        } else {
            col("Map and game variant", TableColumnWidth::Stretch(1.0));
        }
        col("Weight", TableColumnWidth::Fixed(WEIGHT_W));
        col("Chance", TableColumnWidth::Fixed(CHANCE_W));
        col("", TableColumnWidth::Fixed(if wide { tools_width() } else { theme::control_h() }));
        theme::table_head(ui, &[]);
        for (i, r) in h.records.iter_mut().enumerate() {
            let _id = ui.push_id(i as i32);
            ui.table_next_row();
            ui.table_next_column();
            ui.align_text_to_frame_padding();
            ui.text(format!("{}", i + 1));
            ui.table_next_column();
            let before = r.id;
            map_picker(ui, view, r, ui.content_region_avail()[0]);
            fr.changed(ui, r.id != before, key(("map", sel, i)));
            if let Some(variant) = map_variant_picker(ui, view, r, ui.content_region_avail()[0]) {
                map_pick = Some((i, variant));
            }
            if wide {
                ui.table_next_column();
            }
            if let Some(v) = variant_picker(ui, view, r, ui.content_region_avail()[0]) {
                pick = Some((i, v));
            }
            ui.table_next_column();
            let mut w = r.dwords[0].clamp(1, MAX_WEIGHT);
            let width = ui.content_region_avail()[0];
            let c = controls::count_bar(ui, "playlist-weight", "", &mut w, 1, MAX_WEIGHT, width);
            if c {
                weight = Some((i, w));
            }
            ui.set_item_tooltip(format!("Entry {}'s weight: its chance is its share of the playlist's weights", i + 1));
            fr.changed(ui, c, key(("weight", sel, i)));
            ui.table_next_column();
            let chance = chances.get(i).copied().unwrap_or(0.0) as f32;
            let percent = format!("{:.1}%", 100.0 * chance);
            share_bar(ui, ui.content_region_avail()[0], chance, &percent, "100.0%", &format!("{percent} of the matches"));
            ui.table_next_column();
            if wide {
                row_tools(ui, i, n, &mut op);
            } else if let Some(o) = row_menu(i, n, ui) {
                op = Some(o);
            }
        }
    }
    let add_item = ToolItem::new(Mark::Font(icon::PLUS), "playlist-add-entry", "Add an entry (a copy of the last one)")
        .off((n >= MAX_RECORDS).then_some("A playlist holds no more entries"));
    if controls::icon_tool(ui, &add_item) {
        add = true;
    }
    if let Some((i, v)) = pick
        && let Err(e) = model::set_variant(&mut h.records[i], &v)
    {
        fr.error = Some(format!("entry {}: {e}", i + 1));
    }
    // The row buttons, weights and Add are the command layer's playlist
    // edits, as the agent API's playlist.entry calls.
    let (playlist, mut edits) = (sel, Vec::new());
    if let Some((entry, weight)) = weight {
        edits.push(PlaylistEdit::Weight {
            playlist,
            entry,
            weight,
        });
    }
    if let Some((entry, variant)) = map_pick {
        edits.push(PlaylistEdit::MapVariant { playlist, entry, variant });
    }
    if add {
        edits.push(PlaylistEdit::Add { playlist, map: None });
    }
    if let Some(op) = op {
        edits.push(match op {
            RowOp::Up(entry) => PlaylistEdit::Move {
                playlist,
                entry,
                to: entry.saturating_sub(1),
            },
            RowOp::Down(entry) => PlaylistEdit::Move {
                playlist,
                entry,
                to: (entry + 1).min(n.saturating_sub(1)),
            },
            RowOp::Copy(entry) => PlaylistEdit::Duplicate { playlist, entry },
            RowOp::Remove(entry) => PlaylistEdit::Remove { playlist, entry },
        });
    }
    for e in edits {
        if let Err(err) = e.apply_to(h) {
            fr.error = Some(err);
        }
    }
}

/// An entry's tools: move it, duplicate it, remove it.
fn row_tools(ui: &Ui, i: usize, n: usize, op: &mut Option<RowOp>) {
    if chevron_tool(ui, "playlist-entry-up", "Move up", theme::Chevron::Up, (i == 0).then_some("Already the first entry")) {
        *op = Some(RowOp::Up(i));
    }
    ui.same_line_with_spacing(0.0, theme::SEGMENT_GAP);
    if chevron_tool(ui, "playlist-entry-down", "Move down", theme::Chevron::Down, (i + 1 >= n).then_some("Already the last entry")) {
        *op = Some(RowOp::Down(i));
    }
    ui.same_line_with_spacing(0.0, theme::SEGMENT_GAP);
    let copy = ToolItem::new(Mark::Font(icon::COPY), "playlist-entry-copy", "Duplicate")
        .off((n >= MAX_RECORDS).then_some("A playlist holds no more entries"));
    if controls::icon_tool(ui, &copy) {
        *op = Some(RowOp::Copy(i));
    }
    ui.same_line_with_spacing(0.0, theme::SEGMENT_GAP);
    let remove = ToolItem::new(Mark::Font(icon::TRASH), "playlist-entry-remove", "Remove").off((n <= 1).then_some("A playlist keeps one entry"));
    if controls::icon_tool(ui, &remove) {
        *op = Some(RowOp::Remove(i));
    }
}

/// An entry's tools in one menu (a chevron button, one control high),
/// for a table too narrow for the four icons: the same edits, each with
/// why it is off.
fn row_menu(i: usize, n: usize, ui: &Ui) -> Option<RowOp> {
    use controls::MenuItem;
    let full = (n >= MAX_RECORDS).then_some("A playlist holds no more entries");
    controls::rich_menu(ui, "", "playlist-entry-menu", &format!("Move, duplicate or remove entry {}", i + 1), || {
        vec![
            MenuItem::new(RowOp::Up(i), "playlist-entry-up", icon::MOVE, "Move up", "One place earlier")
                .off((i == 0).then_some("It is the first entry"))
                .row(),
            MenuItem::new(RowOp::Down(i), "playlist-entry-down", icon::MOVE, "Move down", "One place later")
                .off((i + 1 >= n).then_some("It is the last entry"))
                .row(),
            MenuItem::new(RowOp::Copy(i), "playlist-entry-copy", icon::COPY, "Duplicate", "A copy after it")
                .off(full)
                .row(),
            MenuItem::new(RowOp::Remove(i), "playlist-entry-remove", icon::TRASH, "Remove", "Take it out of the playlist")
                .off((n <= 1).then_some("A playlist keeps one entry"))
                .row(),
        ]
    })
}

fn map_picker(ui: &Ui, view: &EditView<'_>, r: &mut EditRecord, width: f32) {
    let Some(c) = view.catalog else {
        ui.text_disabled(format!("map id {}", r.id));
        return;
    };
    let shown = c
        .map_by_id(r.id)
        .map(|m| m.name.clone())
        .unwrap_or_else(|| format!("id {} (not a map in this game)", r.id));
    if let Some(_c) = theme::combo(ui, "##map", &shown, width) {
        let group = MapGroup::Multiplayer;
        let mut maps: Vec<_> = c
            .maps
            .iter()
            .filter(|m| MapGroup::classify(m.key.as_deref().unwrap_or_default(), group) == group)
            .collect();
        maps.sort_by_cached_key(|m| (group.sort_key(&m.name), m.id));
        let mut last = None;
        for m in maps {
            super::map_list::section(ui, &mut last, group);
            if crate::ui::controls::option_row(ui, &m.name, m.id == r.id) {
                map_variants::set_map(r, m.id);
            }
            if !m.description.is_empty() {
                ui.set_item_tooltip(&m.description);
            }
        }
    }
}

/// The Forge map variant the entry plays its map as, under the map: shown
/// for a map with variants to pick, or an entry that has one. Returns the
/// one picked, `None` within for the map plain.
fn map_variant_picker(ui: &Ui, view: &EditView<'_>, r: &EditRecord, width: f32) -> Option<Option<MapVariantChoice>> {
    let of_map: Vec<&MapVariantChoice> = view.map_variants.iter().filter(|v| v.is_of(r.id)).collect();
    if of_map.is_empty() && r.map_variant.is_none() {
        return None;
    }
    let shown = playlist_variants::label(view.map_variants, r.map_variant);
    let _combo = theme::combo(ui, "##map-variant", &shown, width)?;
    let mut picked = None;
    if controls::option_row(ui, playlist_variants::label(&[], None), r.map_variant.is_none()) {
        picked = Some(None);
    }
    for (k, v) in of_map.into_iter().enumerate() {
        // Two variants can share a name.
        let _id = ui.push_id(k);
        if controls::option_row(ui, &v.name, r.map_variant == Some(v.id)) {
            picked = Some(Some(v.clone()));
        }
        ui.set_item_tooltip(&v.asset);
    }
    picked
}

/// The entry's variant as a combo of the picker's choices; returns the one
/// picked.
fn variant_picker(ui: &Ui, view: &EditView<'_>, r: &EditRecord, width: f32) -> Option<GameVariant> {
    let current = model::entry_variant(view.base, r);
    let mut shown = current
        .as_ref()
        .map(variant_label)
        .unwrap_or_else(|| "-".into());
    if r.picked.is_some() {
        shown.push_str("  (picked)");
    }
    let _combo = theme::combo(ui, "##variant", &shown, width)?;
    let Some(c) = view.choices else {
        ui.text_disabled("No variants read yet.");
        return None;
    };
    let mut picked = None;
    // A hopper plays scripted variants and built-in Firefight sets only:
    // the matchmaking lineup's, the Firefight sets, and the saved and
    // loaded ones that run a rules script or name a built-in set. The
    // disc's built-ins run none, so they are not offered.
    let mut any = false;
    for (title, list) in [
        ("Matchmaking", &c.matchmaking),
        ("Firefight", &c.firefight),
        ("Saved", &c.saved),
        ("Files", &c.files),
    ] {
        let scripted: Vec<&Choice> = list
            .iter()
            .filter(|ch| model::needs_script(&ch.variant).is_none())
            .collect();
        if scripted.is_empty() {
            continue;
        }
        any = true;
        theme::section(ui, title);
        for (k, ch) in scripted.into_iter().enumerate() {
            if let Some(v) = choice_row(ui, ch, current.as_ref(), title, k) {
                picked = Some(v);
            }
        }
    }
    if !any {
        ui.text_disabled("No scripted variants: save one made from a script, or load a .h2variant file.");
    }
    picked
}

/// One choice: disabled, with the reasons on hover, when the game would
/// reject it.
fn choice_row(
    ui: &Ui,
    ch: &Choice,
    current: Option<&GameVariant>,
    group: &str,
    k: usize,
) -> Option<GameVariant> {
    let problems: Vec<String> = ch.problems.iter().map(|p| format!("+{:#x}: {}", p.offset, p.what)).collect();
    let why = format!("The game would reject it: {}", problems.join("; "));
    let d = theme::off_if(ui, !ch.usable(), &why);
    let clicked = ui
        .selectable_config(format!("{}##{group}-{k}", ch.label()))
        .selected(current == Some(&ch.variant))
        .build();
    d.end();
    clicked.then(|| ch.variant.clone())
}

/// Presets, variant files and the raw fields of the shown playlist.
pub fn inspector(
    ui: &Ui,
    app: &mut App,
    st: &mut PlaylistsUi,
    fonts: &Fonts,
    dialogs: bool,
    actions: &mut Vec<Action>,
) {
    if !states::panel(ui, app, Panel::PlaylistInspector) {
        return;
    }
    let sel = app.hopper_selected.min(HOPPERS - 1);
    let note = app.hoppers.catalog_note();
    let mut preset = app.hopper_preset;
    let out = app.hoppers.edit_with(|hoppers, view| {
        let mut fr = Frame::default();
        theme::bold_text(ui, fonts, "Start from a preset");
        let shown = preset
            .and_then(|i| PRESETS.get(i))
            .map(|p| format!("{} - {}", p.label, p.era))
            .unwrap_or_else(|| "Choose a historical playlist...".into());
        if let Some(_c) = theme::combo(ui, "##preset", &shown, ui.content_region_avail()[0]) {
            if ui
                .selectable_config("(none)")
                .selected(preset.is_none())
                .build()
            {
                preset = None;
            }
            for (i, p) in PRESETS.iter().enumerate() {
                if ui
                    .selectable_config(format!("{} - {}##preset-{i}", p.label, p.era))
                    .selected(preset == Some(i))
                    .build()
                {
                    preset = Some(i);
                }
            }
        }
        // The disc the presets resolve against is away: a band that wraps,
        // with the command that opens one.
        if let Some(note) = &note {
            states::draw(ui, &State::stale_with(note.as_str(), Fix::OpenSource), false);
        }
        if let Some(p) = preset.and_then(|i| PRESETS.get(i)) {
            let r = presets::resolve(p, view.catalog, view.baseline);
            let f = ui.push_font(fonts.bold);
            ui.text_wrapped(&r.title);
            f.pop();
            ui.text_wrapped(&r.description);
            if let Some(u) = p.uncertain {
                ui.text_disabled(format!("From memory: {u}."));
            }
            for g in r.games.iter().filter(|g| g.missing.is_none()) {
                ui.bullet_text(&g.label);
            }
            if let Some(line) = unavailable_line(&r.games) {
                ui.text_colored(theme::DIM, line);
            }
            let fill_item = ToolItem::new(
                Mark::Font(icon::CHECK),
                "playlist-fill",
                format!("Fill playlist {} with {} entries", sel + 1, r.records.len()),
            )
            .off(r.records.is_empty().then_some("None of this preset's games is available"));
            if controls::icon_tool(ui, &fill_item) {
                hoppers[sel] = presets::apply(&hoppers[sel], &r);
                preset = None;
                fr.seal = true;
            }
        }
        ui.separator();
        variant_files(ui, view, st, fonts, dialogs, actions);
        ui.separator();
        if theme::fold(ui, "Advanced: raw fields", false) {
            advanced(ui, &mut hoppers[sel], sel, &mut fr);
        }
        let k = fr.key;
        (fr, k)
    });
    app.hopper_preset = preset;
    if let Some(fr) = out
        && fr.seal
    {
        app.hoppers.seal();
    }
}

/// The preset games that cannot be used, as one row: how many and why
/// (the reason once when they share it, else each game with its own).
fn unavailable_line(games: &[presets::ResolvedGame]) -> Option<String> {
    let gone: Vec<(&str, &str)> = games
        .iter()
        .filter_map(|g| g.missing.as_deref().map(|why| (g.label.as_str(), why)))
        .collect();
    let (_, first) = *gone.first()?;
    let n = gone.len();
    let count = format!("{n} game{} unavailable", if n == 1 { "" } else { "s" });
    if gone.iter().all(|(_, why)| *why == first) {
        return Some(format!("{count}: {first}"));
    }
    let each: Vec<String> = gone.iter().map(|(label, why)| format!("{label} ({why})")).collect();
    Some(format!("{count}: {}", each.join(", ")))
}

/// Pick a `.h2variant` file to load into the picker.
fn import_dialog(dialogs: bool) -> Option<PathBuf> {
    if !dialogs {
        return None;
    }
    crate::ui::file_dialog::FileDialog::new()
        .set_title("Load a game variant")
        .add_filter("Game variant", &[variants::portable::EXTENSION])
        .pick_file()
}

/// Loading `.h2variant` files into the picker and re-reading the saves.
fn variant_files(
    ui: &Ui,
    view: &EditView<'_>,
    st: &mut PlaylistsUi,
    fonts: &Fonts,
    dialogs: bool,
    actions: &mut Vec<Action>,
) {
    theme::bold_text(ui, fonts, "Variants for the entries");
    if let Some(c) = view.choices {
        let kinds = [
            (icon::DISC, c.builtins.len(), "built-in", "Built-in variants"),
            (icon::FILE, c.saved.len(), "saved", "Variants saved in ick"),
            (icon::FOLDER_OPEN, c.files.len(), "from files", "Variants loaded from .h2variant files"),
        ];
        // Passive counts: outlined, quieter than the file field and its
        // actions, and each wraps whole to the next line.
        let right = ui.cursor_screen_pos()[0] + ui.content_region_avail()[0];
        for (k, (glyph, n, word, tip)) in kinds.into_iter().enumerate() {
            let text = format!("{n} {word}");
            if k > 0 && ui.item_rect_max()[0] + 6.0 + controls::count_badge_width(ui, &text) <= right {
                ui.same_line_with_spacing(0.0, 6.0);
            }
            controls::count_badge(ui, Mark::Font(glyph), &text);
            ui.set_item_tooltip(tip);
        }
        for n in &c.notes {
            ui.text_wrapped(n);
        }
    }
    ui.set_next_item_width(-1.0);
    ui.input_text("##variant-path", &mut st.variant_path)
        .hint("a .h2variant file")
        .build();
    let empty = st.variant_path.trim().is_empty();
    let browse = ToolItem::new(Mark::Font(icon::FOLDER_OPEN), "playlist-variant-browse", "Browse for a .h2variant file");
    let load = ToolItem::new(Mark::Font(icon::PACKAGE_OPEN), "playlist-variant-load", "Load the file named above")
        .off(empty.then_some("Type or browse to a .h2variant file first"));
    let refresh = ToolItem::new(Mark::Font(icon::ROTATE), "playlist-variant-refresh", "Read the saved game and map variants again");
    match controls::icon_toolbar(ui, &[[browse].as_slice(), [load, refresh].as_slice()]) {
        Some((0, _)) => {
            if let Some(p) = import_dialog(dialogs) {
                st.variant_path = p.display().to_string();
                actions.push(Action::LoadVariantFile(p));
            }
        }
        Some((1, 0)) => actions.push(Action::LoadVariantFile(PathBuf::from(st.variant_path.trim()))),
        Some((1, _)) => actions.push(Action::RefreshPickerVariants),
        _ => {}
    }
}

/// The fields a playlist carries besides its text and entries. The game
/// validates some of them; the help says so.
fn advanced(ui: &Ui, h: &mut EditHopper, sel: usize, fr: &mut Frame) {
    ui.text_colored(
        theme::WARN,
        "The entry string, flags and second dword lie inside the entry's game variant, and \
         the name field overlaps a table the game validates: change them only if you know \
         the bytes.",
    );
    let label_w = 110.0;
    ui.align_text_to_frame_padding();
    ui.text_disabled("Name (ASCII)");
    ui.same_line_with_pos(label_w);
    ui.set_next_item_width(-1.0);
    let c = ui.input_text("##raw-name", &mut h.name).build();
    clip(&mut h.name, MAX_NAME);
    fr.changed(ui, c, key(("name", sel)));
    for (label, value, options) in [
        ("Type", &mut h.hopper_type, &TYPES[..]),
        ("Status", &mut h.status, &STATUSES[..]),
    ] {
        ui.align_text_to_frame_padding();
        ui.text_disabled(label);
        ui.same_line_with_pos(label_w);
        ui.set_next_item_width(-1.0);
        let shown = options
            .iter()
            .find(|(v, _)| v == value)
            .map(|(_, l)| l.to_string())
            .unwrap_or_else(|| format!("{value} (out of range)"));
        if let Some(_c) = theme::combo(ui, &format!("##raw-{label}"), &shown, 160.0) {
            for (v, l) in options {
                if crate::ui::controls::option_row(ui, *l, *v == *value) {
                    *value = *v;
                    fr.seal = true;
                }
            }
        }
    }
    ui.align_text_to_frame_padding();
    ui.text_disabled("Ranges");
    ui.same_line_with_pos(label_w);
    let mut r = h.ranges.map(i64::from);
    let each = ((ui.content_region_avail()[0] - 4.0 * (r.len() as f32 - 1.0)) / r.len() as f32).max(30.0);
    let mut c = false;
    for (k, x) in r.iter_mut().enumerate() {
        if k > 0 {
            ui.same_line_with_spacing(0.0, 4.0);
        }
        c |= theme::number_i64(ui, &format!("##ranges-{k}"), x, each, 1.0, 0, i64::from(i32::MAX));
    }
    if c {
        h.ranges = r.map(|x| x.max(0) as u32);
    }
    fr.changed(ui, c, key(("ranges", sel)));
    ui.spacing();
    let flags = TableFlags::ROW_BG | TableFlags::BORDERS_INNER_V;
    if let Some(_t) = ui.begin_table_with_flags("##raw-records", 5, flags) {
        for name in ["#", "map id", "string", "flags", "dword 2"] {
            ui.table_setup_column(name, TableColumnFlags::NONE, None);
        }
        theme::table_head(ui, &[]);
        for (i, r) in h.records.iter_mut().enumerate() {
            let _id = ui.push_id(i as i32);
            ui.table_next_row();
            ui.table_next_column();
            ui.text(format!("{}", i + 1));
            ui.table_next_column();
            ui.set_next_item_width(-1.0);
            let mut id = r.id as i32;
            let c = ui.input_int("##id", &mut id);
            if c {
                map_variants::set_map(r, id.max(0) as u32);
            }
            fr.changed(ui, c, key(("raw-id", sel, i)));
            ui.table_next_column();
            ui.set_next_item_width(-1.0);
            let c = ui.input_text("##string", &mut r.string).build();
            clip(&mut r.string, MAX_STRING);
            fr.changed(ui, c, key(("raw-string", sel, i)));
            ui.table_next_column();
            ui.set_next_item_width(-1.0);
            let mut flags = format!("{:08x}", r.flags);
            let c = ui
                .input_text("##flags", &mut flags)
                .chars_hexadecimal(true)
                .build();
            if c && let Ok(v) = u32::from_str_radix(flags.trim(), 16) {
                r.flags = v;
            }
            fr.changed(ui, c, key(("raw-flags", sel, i)));
            ui.table_next_column();
            ui.set_next_item_width(-1.0);
            let mut d2 = r.dwords[1] as i32;
            let c = ui.input_int("##dword2", &mut d2);
            if c {
                r.dwords[1] = d2 as u32;
            }
            fr.changed(ui, c, key(("raw-dword2", sel, i)));
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Blind review #41: a removed playlist's row keeps its name.
    #[test]
    fn a_row_keeps_the_playlists_name() {
        let f = live_proto::hopper::HopperFile::default_set();
        let mut hs = model::load(&f);
        assert_eq!(title_of(&hs[0]), "Rumble Pit");
        model::clear_playlist(&mut hs[0]);
        assert_eq!(title_of(&hs[0]), "Rumble Pit \u{b7} removed on save");
    }

    #[test]
    fn a_playlist_fills_in_share_of_the_entry_room() {
        assert_eq!(fill(0), 0.0);
        assert_eq!(fill(MAX_RECORDS), 1.0);
        assert_eq!(fill(MAX_RECORDS * 3), 1.0);
        assert!((fill(MAX_RECORDS / 4) - 0.25).abs() < 1e-6);
    }

    #[test]
    fn unavailable_games_are_one_line_with_the_reason() {
        let game = |label: &str, why: Option<&str>| presets::ResolvedGame {
            label: label.into(),
            record: None,
            missing: why.map(Into::into),
        };
        assert_eq!(unavailable_line(&[game("A", None)]), None);
        let same = [game("A", Some("not on the disc")), game("B", Some("not on the disc")), game("C", None)];
        assert_eq!(unavailable_line(&same).as_deref(), Some("2 games unavailable: not on the disc"));
        let one = [game("A", Some("no map"))];
        assert_eq!(unavailable_line(&one).as_deref(), Some("1 game unavailable: no map"));
        let mixed = [game("A", Some("x")), game("B", Some("y"))];
        assert_eq!(unavailable_line(&mixed).as_deref(), Some("2 games unavailable: A (x), B (y)"));
    }

    #[test]
    fn a_hopper_type_is_named_without_its_number() {
        assert_eq!(type_name(3), "unranked teams");
        assert_eq!(type_name(5), "clan match");
        assert_eq!(type_name(9), "type 9");
    }
}
