//! The Content step: what goes on the device. The four sources each on a
//! row with a status chip and Choose… / Clear; for Apple, one packaging
//! choice with its consequence; then what the last look found, grouped and
//! folded (disc images, imported levels, custom maps by mode, content
//! packages), each row a name with its size or why dim beside it and its
//! hashes on hover. See docs/apps/studio/home.md#device-builds.
//!
//! ```text
//! Halo 2    [disc/halo2.iso                 ] (Found · 4.2 GB) Choose… Clear
//! Map Pack  [Auto-detect, or off            ] (Auto · none)    Choose…
//! Packaging [Bundled|ISO in Files]  Everything goes inside the app: …
//!  Detected content 29 ─────────────────────────────── 4.3 GB
//!  ▸ ◎ Disc images 3                                    8.1 GB
//!  ▾ ▣ Firefight kits 11                               420 KB
//!       ✓ Lockout                              33 KB · no lightmaps
//! ```
use std::collections::BTreeMap;
use std::path::Path;

use dear_imgui_rs::Ui;

use super::{Panel, choice, status::readable};
use crate::app::App;
use crate::app::commands::menu_bar::WindowItem;
use crate::device_build::{Action, Target};
use crate::device_discovery::{self, Found, Slot, size_words};
use crate::theme::{self, icon};
use crate::ui::controls::{self, drawer};

/// Said when the last look found no custom map: what Install and Data can
/// send, and how to make one (`device_discovery::content`).
pub(super) const NO_CUSTOM_MAPS: &str = "No custom maps to send. A custom map is a map package in this data root's maps folder: make one with New scenario or a block-out build, then press Refresh. A loose .map file does not go.";

/// A source's state, as its chip says it.
pub(super) struct Chip {
    pub(super) words: String,
    pub(super) tone: [f32; 4],
    /// The source is there (or deliberately left out).
    pub(super) ok: bool,
}

fn chip(words: impl Into<String>, tone: [f32; 4], ok: bool) -> Chip {
    Chip { words: words.into(), tone, ok }
}

/// The size of `path` (relative to the checkout `root`), when it is a file.
fn file_size(root: Option<&Path>, path: &str) -> Option<u64> {
    let path = Path::new(path.trim());
    let path = match root {
        Some(root) if path.is_relative() => root.join(path),
        _ => path.to_owned(),
    };
    std::fs::metadata(path).ok().filter(|m| m.is_file()).map(|m| m.len())
}

/// The chip of source `slot` with the value typed or picked.
pub(super) fn source_chip(slot: Slot, value: &str, root: Option<&Path>) -> Chip {
    let value = value.trim();
    match (slot, value) {
        (Slot::Halo2, "") => match file_size(root, "disc/halo2.iso") {
            Some(b) => chip(format!("Default · {}", size_words(b)), theme::OK, true),
            None => chip("Missing · required", theme::ERROR, false),
        },
        (Slot::MapPack, "off" | "false" | "no" | "0") => chip("Off", theme::DIM, true),
        (Slot::MapPack, "") => match file_size(root, "disc/mappack.iso") {
            Some(b) => chip(format!("Auto · {}", size_words(b)), theme::OK, true),
            None => chip("Auto · none found", theme::DIM, true),
        },
        (Slot::Halo1 | Slot::Halo3, "") => chip("Not included", theme::DIM, true),
        (_, path) => match file_size(root, path) {
            Some(b) => chip(format!("Found · {}", size_words(b)), theme::OK, true),
            None => chip("Missing", theme::ERROR, false),
        },
    }
}

/// A group of what the last look found.
struct Group {
    key: String,
    title: String,
    glyph: &'static str,
    count: usize,
    bytes: u64,
    note: String,
    rows: Vec<Item>,
}

enum Item {
    /// A row of the look's content list.
    Content(usize),
    /// Level `.1` of the store row `.0`.
    Level(usize, usize),
}

/// The look's content as groups, in the order they first appear.
fn groups(found: &Found, root: Option<&Path>) -> Vec<Group> {
    let mut order: Vec<Group> = Vec::new();
    let mut at = BTreeMap::new();
    let mut group = |key: String, title: String, glyph| -> usize {
        *at.entry(key.clone()).or_insert_with(|| {
            order.push(Group { key, title, glyph, count: 0, bytes: 0, note: String::new(), rows: Vec::new() });
            order.len() - 1
        })
    };
    let mut adds = Vec::new();
    for (i, c) in found.content.iter().enumerate() {
        let g = match c.origin {
            "disc" => group("disc".into(), "Disc images".into(), icon::DISC),
            "store" => group(format!("store-{}", c.game), format!("{} levels", c.game), icon::MAP),
            "map" => match c.custom.as_ref().and_then(|m| m.mode.as_deref()) {
                Some("firefight") => group("mode-firefight".into(), "Firefight kits".into(), icon::SHIELD),
                Some(mode) => group(format!("mode-{mode}"), format!("{} variants", content::manifest::mode_label(mode)), icon::LAYERS),
                None => group("maps".into(), "Custom maps".into(), icon::MAP_PLUS),
            },
            _ => group("packages".into(), "Content packages".into(), icon::PACKAGE),
        };
        adds.push((g, i));
    }
    for (g, i) in adds {
        let c = &found.content[i];
        let entry = &mut order[g];
        match c.origin {
            "store" => {
                entry.count += c.levels.len();
                entry.rows.extend((0..c.levels.len()).map(|j| Item::Level(i, j)));
                entry.note = match (&c.carry, &c.unavailable) {
                    (Some(carry), _) => format!(
                        "from {}",
                        carry.iso.file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_default()
                    ),
                    (None, Some(_)) => "disc image not in the disc folder".into(),
                    _ => String::new(),
                };
            }
            origin => {
                entry.count += 1;
                entry.rows.push(Item::Content(i));
                entry.bytes += match origin {
                    "disc" => file_size(root, &c.path).unwrap_or(0),
                    _ => c.custom.as_ref().map_or(0, |m| m.bytes()),
                };
                if origin == "package" {
                    entry.note = "stay on this Mac".into();
                }
            }
        }
    }
    order
}

/// A custom map's name as a row shows it: the manifest's title without the
/// package name after it, and without the mode its group already says.
fn map_title(label: &str, name: &str) -> String {
    let title = label.strip_suffix(&format!(" ({name})")).unwrap_or(label);
    match content::manifest::split_variant_name(title) {
        Some((_, map)) => map.to_owned(),
        None if title == name => readable(name).0,
        None => title.to_owned(),
    }
}

/// The first clause of a reason, for a row's dim detail.
fn short(why: &str) -> &str {
    why.split([':', ';']).next().unwrap_or(why).trim()
}

impl Panel {
    /// The Content step's body for `target`.
    pub(super) fn content_details(&mut self, ui: &Ui, app: &mut App, target: Target, dialogs: bool) {
        if !target.takes_iso(Action::Build) {
            controls::note(ui, "The viewer streams stereo video from a Mac. It needs no disc on the headset.", None);
            return;
        }
        let root = self.root();
        let apple = target.apple();
        let external = apple && self.external;
        let later = if external { "Sent with Data after installing" } else { "" };
        let rows: [(&str, &str, &str, Slot); 4] = [
            ("Halo 2", "device-iso", "disc/halo2.iso, the default", Slot::Halo2),
            ("Map Pack", "device-mappack", "Auto-detect, or enter off", Slot::MapPack),
            ("Halo 1", "device-halo1", "Optional · Halo 1 Xbox ISO", Slot::Halo1),
            ("Halo 3", "device-halo3", "Optional · Halo 3 ISO", Slot::Halo3),
        ];
        for (label, id, hint, slot) in rows {
            let value = match slot {
                Slot::Halo2 => &mut self.iso,
                Slot::MapPack => &mut self.mappack,
                Slot::Halo1 => &mut self.halo1,
                Slot::Halo3 => &mut self.halo3,
            };
            let mut state = source_chip(slot, value, root.as_deref());
            if slot != Slot::Halo2 && external && !value.trim().is_empty() {
                state = chip(later, theme::DIM, true);
            }
            if source_row(ui, label, id, hint, value, &state, dialogs, disc_dialog) {
                self.error = None;
            }
        }
        if !self.halo1.is_empty() || !self.halo3.is_empty() {
            controls::note(
                ui,
                "Halo 1 and Halo 3 levels import into the Halo 2 engine. Conversion can take time and several GB.",
                None,
            );
        }
        if apple {
            ui.dummy([0.0, 2.0]);
            let col = label_column(ui);
            let start = ui.cursor_pos()[0];
            ui.align_text_to_frame_padding();
            ui.text("Packaging");
            ui.same_line_with_pos(start + col);
            let separate = crate::device_build::external_words(target);
            if let Some(mode) = choice(ui, &["Bundled", separate], "device-content", usize::from(self.external)) {
                self.external = mode == 1;
                self.error = None;
            }
            let consequence = match (self.external, target) {
                (false, _) => "Everything goes inside the app: the disc, the Map Pack, imported levels and the custom maps picked. One install, a larger app; Data cannot add to it later.",
                (true, Target::Ios) => "A smaller app with no maps inside. The build still reads the Halo 2 disc to generate code; send the disc and maps with Data after installing, or open the ISO from Files.",
                (true, _) => "A smaller app with no maps inside. The build still reads the Halo 2 disc to generate code; send the disc and maps with Data after installing.",
            };
            ui.indent_by(col);
            controls::note(ui, consequence, None);
            ui.unindent_by(col);
        }
        self.detected(ui, app, root.as_deref());
    }

    /// What the last look found, grouped and folded, with the custom map
    /// picks first and the carry step last.
    fn detected(&mut self, ui: &Ui, app: &mut App, root: Option<&Path>) {
        // The picks first, whatever the look found: a pick it no longer
        // offers keeps its way out even when the look found nothing.
        self.custom_selection(ui, app);
        let maps = app.device_build.scan.found.as_ref().map(|f| f.content.iter().any(|c| c.origin == "map"));
        if maps == Some(false) {
            controls::note(ui, NO_CUSTOM_MAPS, None);
            if controls::action(ui, "New scenario…", "device-new-scenario") {
                app.window_menus.queued.push(WindowItem::NewMap);
            }
        }
        let Some(found) = app.device_build.scan.found.as_ref() else {
            return;
        };
        if found.content.is_empty() {
            return;
        }
        let groups = groups(found, root);
        let total: usize = groups.iter().map(|g| g.count).sum();
        let bytes: u64 = groups.iter().map(|g| g.bytes).sum();
        theme::section_gap(ui);
        drawer::section_note(ui, "Detected content", Some(total), &if bytes > 0 { size_words(bytes) } else { String::new() });
        for g in &groups {
            let open = self.groups_open.contains(&g.key);
            let count = g.count.to_string();
            let meta = match (g.bytes, g.note.is_empty()) {
                (0, _) => g.note.clone(),
                (b, true) => size_words(b),
                (b, false) => format!("{} · {}", size_words(b), g.note),
            };
            let id = format!("{}###device-group-{}", g.title, g.key);
            let hit = drawer::Row::new(&id, &g.title)
                .glyph(g.glyph, theme::DIM)
                .fold(open)
                .note(&count, theme::FAINT)
                .meta(&meta, theme::FAINT)
                .draw(ui);
            if hit.clicked {
                if open {
                    self.groups_open.remove(&g.key);
                } else {
                    self.groups_open.insert(g.key.clone());
                }
            }
            if open {
                for item in &g.rows {
                    self.found_row(ui, found, item);
                }
            }
        }
        let carries = found.carries();
        if !carries.is_empty() {
            ui.dummy([0.0, 4.0]);
            let mut options = self.options(Action::Install);
            let off = options.clone().carry(Action::Install, &carries).err();
            if controls::action_off(ui, "Carry imported levels", "device-carry", off.as_deref())
                && off.is_none()
                && options.carry(Action::Install, &carries).is_ok()
            {
                self.halo1 = options.halo1;
                self.halo3 = options.halo3;
                self.error = None;
            }
        }
    }

    /// One row under an open group.
    fn found_row(&mut self, ui: &Ui, found: &Found, item: &Item) {
        match *item {
            Item::Level(i, j) => {
                let c = &found.content[i];
                let level = &c.levels[j];
                let tip = match (&c.carry, &c.unavailable) {
                    (Some(carry), _) => format!("{level}\nCarried from {} by Carry imported levels", carry.iso.display()),
                    (_, Some(why)) => format!("{level}\n{why}"),
                    _ => level.clone(),
                };
                let ink = if c.carry.is_some() { theme::TEXT } else { theme::DIM };
                drawer::Row::new(&format!("{level}###device-found-{i}-{j}"), level).indent(1).ink(ink).tip(&tip).draw(ui);
            }
            Item::Content(i) => {
                let c = &found.content[i];
                if let Some(slot) = c.slot {
                    let field = match slot {
                        Slot::Halo2 => &mut self.iso,
                        Slot::MapPack => &mut self.mappack,
                        Slot::Halo1 => &mut self.halo1,
                        Slot::Halo3 => &mut self.halo3,
                    };
                    let on = field.trim() == c.path;
                    let file = Path::new(&c.path).file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_default();
                    let meta = match file_size(None, &c.path) {
                        Some(b) => format!("{file} · {}", size_words(b)),
                        None => file,
                    };
                    let tip = format!("{}\nClick to use it for {}", c.path, c.label);
                    let hit = drawer::Row::new(&format!("{}###device-found-{i}", c.label), &c.label)
                        .indent(1)
                        .glyph(if on { icon::CHECK } else { icon::DISC }, if on { theme::ACCENT } else { theme::DIM })
                        .selected(on)
                        .meta(&meta, theme::FAINT)
                        .meta_fit(theme::fit_key)
                        .tip(&tip)
                        .draw(ui);
                    if hit.clicked {
                        *field = c.path.clone();
                        self.error = None;
                    }
                } else if let Some(custom) = &c.custom {
                    // A custom map: a click adds it to `custom=` or takes it out.
                    let on = self.custom.contains(&custom.name);
                    let title = map_title(&c.label, &custom.name);
                    let lights = match custom.lightmaps.len() {
                        0 => "no lightmaps".to_owned(),
                        1 => "1 lightmap".to_owned(),
                        n => format!("{n} lightmaps"),
                    };
                    let meta = format!("{} · {lights}", size_words(custom.bytes()));
                    let files = custom.files.iter().chain(&custom.lightmaps).map(|(f, b)| format!("{f}  {}", size_words(*b))).collect::<Vec<_>>().join("\n");
                    let tip = format!("{}\n{}\n{files}\nClick to {} the device", custom.name, c.path, if on { "keep it off" } else { "send it to" });
                    let hit = drawer::Row::new(&format!("{title}###device-custom-{i}"), &title)
                        .indent(1)
                        .glyph(if on { icon::CHECK } else { icon::MAP }, if on { theme::ACCENT } else { theme::DIM })
                        .selected(on)
                        .meta(&meta, theme::FAINT)
                        .tip(&tip)
                        .draw(ui);
                    if hit.clicked {
                        if on {
                            self.custom.retain(|n| n != &custom.name);
                        } else {
                            self.custom.push(custom.name.clone());
                        }
                        self.error = None;
                    }
                } else {
                    let name = Path::new(&c.path).file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_else(|| c.label.clone());
                    let (title, _) = readable(&name);
                    let why = c.unavailable.as_deref().unwrap_or("Not carried");
                    let tip = format!("{}\n{why}", c.path);
                    let (glyph, tone) = if c.origin == "package" { (icon::PACKAGE, theme::FAINT) } else { (icon::ALERT_TRIANGLE, theme::WARN) };
                    let meta = if c.origin == "package" { "stays on this Mac" } else { short(why) };
                    drawer::Row::new(&format!("{title}###device-found-{i}"), &title)
                        .indent(1)
                        .glyph(glyph, tone)
                        .ink(theme::DIM)
                        .meta(meta, theme::FAINT)
                        .tip(&tip)
                        .draw(ui);
                }
            }
        }
    }

    /// The custom maps picked, drawn whatever the last look found (none,
    /// nothing, or a list without them): each pick it does not offer says
    /// so, with **Remove missing map**, and **Clear selection** drops every
    /// pick. Nothing while none is picked.
    fn custom_selection(&mut self, ui: &Ui, app: &App) {
        if self.custom.is_empty() {
            return;
        }
        let missing = device_discovery::missing_picks(app.device_build.scan.found.as_ref(), &self.custom);
        for name in &missing {
            controls::note(ui, &format!("{name}  ·  not offered by the last look"), Some(theme::WARN));
        }
        if self.remove_missing(ui, app, "device-custom-remove-missing") {
            if self.custom.is_empty() {
                return;
            }
            controls::same_line_if_fits(ui, "Clear selection");
        }
        let picked = match self.custom.len() {
            1 => "Clear selection".to_owned(),
            n => format!("Clear selection ({n})"),
        };
        if controls::action(ui, &picked, "device-custom-clear") {
            self.custom.clear();
            self.error = None;
        }
    }

    /// **Remove missing map** (`id`, one per place it is drawn): drops the
    /// custom map picks the last look does not offer, which the command
    /// refuses. Drawn only when there are some; true when it was drawn.
    pub(super) fn remove_missing(&mut self, ui: &Ui, app: &App, id: &str) -> bool {
        let missing = device_discovery::missing_picks(app.device_build.scan.found.as_ref(), &self.custom);
        if missing.is_empty() {
            return false;
        }
        let label = if missing.len() == 1 { "Remove missing map".to_owned() } else { format!("Remove {} missing maps", missing.len()) };
        if controls::action(ui, &label, id) {
            self.custom.retain(|n| !missing.contains(n));
            self.error = None;
        }
        true
    }

    /// What the Content step's row says: the sources going and the
    /// packaging, or what is missing.
    pub(super) fn content_words(&self, target: Target) -> (String, [f32; 4], bool) {
        if !target.takes_iso(Action::Build) {
            return ("No disc: streams from this Mac".into(), theme::DIM, true);
        }
        let root = self.root();
        let halo2 = source_chip(Slot::Halo2, &self.iso, root.as_deref());
        if !halo2.ok {
            return ("Halo 2 disc missing".into(), theme::ERROR, false);
        }
        let mut parts = vec!["Halo 2".to_owned()];
        let external = target.apple() && self.external;
        if !external {
            let pack = source_chip(Slot::MapPack, &self.mappack, root.as_deref());
            if pack.ok && pack.words != "Off" && !pack.words.ends_with("none found") {
                parts.push("Map Pack".into());
            }
            if !self.halo1.trim().is_empty() {
                parts.push("Halo 1".into());
            }
            if !self.halo3.trim().is_empty() {
                parts.push("Halo 3".into());
            }
            match self.custom.len() {
                0 => {}
                1 => parts.push("1 custom map".into()),
                n => parts.push(format!("{n} custom maps")),
            }
        }
        if target.apple() {
            parts.push(if external { crate::device_build::external_words(target).into() } else { "Bundled".into() });
        }
        (parts.join(" · "), theme::DIM, true)
    }
}

/// The label column of the source rows: the widest label and a gap.
fn label_column(ui: &Ui) -> f32 {
    (ui.calc_text_size("Packaging")[0] + 18.0).round()
}

pub(super) fn disc_dialog() -> crate::ui::file_dialog::FileDialog {
    crate::ui::file_dialog::FileDialog::new().add_filter("Disc image", &["iso", "xiso"])
}

/// One source: its label, the path field, the state chip, then Choose… (when
/// dialogs open) and Clear. The field takes what the rest leaves, and moves
/// under the label where that is under 140 pt. True when the value changed.
#[allow(clippy::too_many_arguments)]
pub(super) fn source_row(
    ui: &Ui,
    label: &str,
    id: &str,
    hint: &str,
    value: &mut String,
    state: &Chip,
    dialogs: bool,
    dialog: impl FnOnce() -> crate::ui::file_dialog::FileDialog,
) -> bool {
    let col = label_column(ui);
    let gap = ui.clone_style().item_spacing()[0];
    let start = ui.cursor_pos()[0];
    let choose = format!("Choose{}###{id}-browse", theme::ELLIPSIS);
    let clear = format!("Clear###{id}-clear");
    let chip_w = theme::caption_width(ui, &state.words) + 2.0 * theme::BADGE_PAD;
    let mut tail = chip_w + gap + theme::action_width(ui, &clear, theme::ButtonKind::Ghost);
    if dialogs {
        tail += gap + theme::action_width(ui, &choose, theme::ButtonKind::Ghost);
    }
    ui.align_text_to_frame_padding();
    ui.text(label);
    let room = ui.content_region_avail()[0] - col - tail - gap;
    if room >= 140.0 {
        ui.same_line_with_pos(start + col);
        ui.set_next_item_width(room);
    } else {
        ui.set_next_item_width(ui.content_region_avail()[0]);
    }
    let mut changed = ui.input_text(format!("##{id}"), value).hint(hint).build();
    if room < 140.0 {
        ui.indent_by(col);
    } else {
        ui.same_line();
    }
    theme::badge(ui, state.tone, &state.words);
    if dialogs {
        ui.same_line();
        if controls::picker(ui, "Choose", &format!("{id}-browse"))
            && let Some(path) = dialog().set_title(format!("Choose {label}")).pick_file()
        {
            *value = path.display().to_string();
            changed = true;
        }
    }
    if !value.is_empty() {
        ui.same_line();
        if controls::ghost(ui, "Clear", &format!("{id}-clear")) {
            value.clear();
            changed = true;
        }
    }
    if room < 140.0 {
        ui.unindent_by(col);
    }
    changed
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn custom_map_titles_drop_the_package_name_and_the_mode() {
        assert_eq!(map_title("Firefight · Lockout (firefight-lockout)", "firefight-lockout"), "Lockout");
        assert_eq!(map_title("Spillway", "spillway"), "Spillway");
        assert_eq!(map_title("stage", "stage"), "stage");
        assert_eq!(short("Stale: manifest.toml changed"), "Stale");
    }

    #[test]
    fn a_missing_halo_2_disc_is_said_and_a_blank_map_pack_is_auto() {
        let none = Path::new("/nonexistent-checkout");
        assert!(!source_chip(Slot::Halo2, "", Some(none)).ok);
        assert!(!source_chip(Slot::Halo2, "/no/such.iso", Some(none)).ok);
        assert!(source_chip(Slot::MapPack, "", Some(none)).ok);
        assert_eq!(source_chip(Slot::MapPack, "off", Some(none)).words, "Off");
        assert_eq!(source_chip(Slot::Halo1, "", Some(none)).words, "Not included");
    }
}
