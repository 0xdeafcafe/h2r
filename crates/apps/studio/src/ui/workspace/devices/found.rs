//! What the last device lookup found (`device_discovery::Scan`), as rows to
//! pick instead of typing: the destination devices and the game content.
//! A row that cannot be used says why. See docs/apps/studio/home.md#device-builds.
use super::Panel;
use crate::app::App;
use crate::app::commands::menu_bar::WindowItem;
use crate::device_build::{Action, Target};
use crate::device_discovery::{self, Slot};
use crate::theme;
use crate::ui::controls;
use dear_imgui_rs::Ui;

/// Said when the last look found no custom map: what Install and Data can
/// send, and how to make one (`device_discovery::content`).
pub(super) const NO_CUSTOM_MAPS: &str = "No custom maps to send. A custom map is a map package in this data root's maps folder: make one with New scenario or a block-out build, then press Refresh. A loose .map file does not go.";

impl Panel {
    /// The devices the last lookup found for `target`; picking one fills
    /// the destination with its stable id. True when Refresh was pressed.
    pub(super) fn detected_devices(&mut self, ui: &Ui, app: &App, target: Target) -> bool {
        let slot = self.device_slot();
        let scan = &app.device_build.scan;
        let scanning = scan.scanning();
        let refresh = controls::action_off(
            ui,
            "Refresh",
            "device-refresh",
            scanning.then_some("Looking for devices"),
        );
        if scanning {
            controls::same_line_if_fits(ui, "Looking for devices…");
            controls::readout(ui, "Looking for devices…", None);
        }
        if matches!(target, Target::Quest | Target::QuestViewer) {
            controls::note(
                ui,
                "Quest headsets are not listed. Leave blank for one USB headset, or enter the ADB serial.",
                None,
            );
            return refresh;
        }
        let Some(found) = &scan.found else {
            return refresh;
        };
        let mut ready = 0;
        for device in &found.devices {
            if device.target != Some(target) {
                continue;
            }
            let kind = if device.simulator {
                "Simulator"
            } else {
                device.kind.as_str()
            };
            let os = if device.os.is_empty() {
                String::new()
            } else {
                format!(" {}", device.os)
            };
            if let Some(why) = &device.unavailable {
                controls::note(
                    ui,
                    &format!("{}  ·  {kind}{os}  ·  {why}", device.name),
                    Some(theme::DIM),
                );
                continue;
            }
            ready += 1;
            let text = format!(
                "{}  ·  {kind}{os}  ·  {}##device-found-{}",
                device.name, device.state, device.id
            );
            let typed = self.devices[slot].trim();
            let on = typed == device.id || device.aliases.iter().any(|a| a == typed);
            if ui.selectable_config(text).selected(on).build() {
                self.devices[slot] = device.id.clone();
                self.error = None;
            }
            if ui.is_item_hovered() {
                ui.set_item_tooltip(&device.id);
            }
        }
        if ready == 0 {
            controls::note(
                ui,
                if target == Target::Xbox {
                    "No console configured. Start Studio with H2_XBOX set to the console address, or enter it below."
                } else if found.apple_listed {
                    "No paired device is available. Connect one and press Refresh."
                } else {
                    "Devices could not be listed. Enter the device under Enter manually."
                },
                None,
            );
        }
        for note in &found.notes {
            controls::note(ui, note, Some(theme::ERROR));
        }
        refresh
    }

    /// Disc images, imported levels and custom maps on this Mac. A disc
    /// image fills its field; imported levels go through the carry step
    /// (`device_build::Options::carry`); a custom map is picked by name
    /// (`custom=`); anything else says why it stays.
    pub(super) fn detected_content(&mut self, ui: &Ui, app: &mut App, action: Action) {
        // The picks first, whatever the look found: a pick it no longer
        // offers keeps its way out even when the look found nothing.
        self.custom_selection(ui, app);
        // A look with no custom map at all: what makes one, and the way there.
        let maps = app.device_build.scan.found.as_ref().map(|f| f.content.iter().any(|c| c.origin == "map"));
        if maps == Some(false) {
            controls::note(ui, NO_CUSTOM_MAPS, None);
            if controls::action(ui, "New scenario…", "device-new-scenario") {
                app.window_menus.queued.push(WindowItem::NewMap);
            }
        }
        let Some(found) = &app.device_build.scan.found else {
            return;
        };
        if found.content.is_empty() {
            return;
        }
        if !theme::fold_count(
            ui,
            "Detected content##device-content-found",
            found.content.len(),
            true,
        ) {
            return;
        }
        for (i, item) in found.content.iter().enumerate() {
            if let Some(slot) = item.slot {
                let field = match slot {
                    Slot::Halo2 => &mut self.iso,
                    Slot::MapPack => &mut self.mappack,
                    Slot::Halo1 => &mut self.halo1,
                    Slot::Halo3 => &mut self.halo3,
                };
                let on = field.trim() == item.path;
                if ui
                    .selectable_config(format!("{}##device-content-{i}", item.label))
                    .selected(on)
                    .build()
                {
                    *field = item.path.clone();
                    self.error = None;
                }
                if ui.is_item_hovered() {
                    ui.set_item_tooltip(&item.path);
                }
            } else if let Some(carry) = &item.carry {
                controls::note(
                    ui,
                    &format!("{}  ·  carried from {}", item.label, carry.iso.display()),
                    None,
                );
            } else if let Some(custom) = &item.custom {
                // A custom map: picking it adds it to `custom=`; the row
                // says what goes with it and its size.
                let on = self.custom.contains(&custom.name);
                let text = format!("{}  ·  {}##device-custom-{i}", item.label, custom.summary());
                if ui.selectable_config(text).selected(on).build() {
                    if on {
                        self.custom.retain(|n| n != &custom.name);
                    } else {
                        self.custom.push(custom.name.clone());
                    }
                    self.error = None;
                }
                if ui.is_item_hovered() {
                    ui.set_item_tooltip(&item.path);
                }
            } else {
                let why = item.unavailable.as_deref().unwrap_or("Not carried");
                controls::note(ui, &format!("{}  ·  {why}", item.label), Some(theme::DIM));
            }
        }
        let carries = found.carries();
        if !carries.is_empty() {
            let mut options = self.options();
            let off = options.clone().carry(action, &carries).err();
            if controls::action_off(
                ui,
                "Carry imported levels",
                "device-carry",
                off.as_deref(),
            ) && off.is_none()
                && options.carry(action, &carries).is_ok()
            {
                self.halo1 = options.halo1;
                self.halo3 = options.halo3;
                self.error = None;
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
}
