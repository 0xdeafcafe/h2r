//! Studio's landing workspace: open a source, choose a level, or return to
//! authored packages. The existing map browser remains the detailed browser.
use dear_imgui_rs::Ui;
use editor_core::map_groups::MapGroup;

use crate::app::{Action, App};
use crate::theme::{self, Fonts, icon};

#[derive(Default)]
pub struct HomeUi {
    level_search: String,
}

pub fn draw(
    ui: &Ui,
    app: &mut App,
    st: &mut HomeUi,
    extraction: &mut super::workspace::WorkspaceUi,
    fonts: &Fonts,
    dialogs: bool,
    actions: &mut Vec<Action>,
) {
    let _pad = ui.push_style_var(dear_imgui_rs::StyleVar::WindowPadding([20.0, 16.0]));
    theme::panel_body_with(
        ui,
        "##studio-home",
        dear_imgui_rs::ChildFlags::ALWAYS_USE_WINDOW_PADDING,
        || {
            {
                let _title = ui.push_font(fonts.title);
                ui.text("Studio");
            }
            ui.text_disabled("Open a level to edit it, or open a package to work across levels.");
            ui.spacing();
            if ui.button(format!("{} Open disc or map…", icon::DISC)) && dialogs {
                if let Some(path) = rfd::FileDialog::new()
                    .set_title("Open a disc image or map")
                    .add_filter("Disc image or map", &["iso", "map"])
                    .pick_file()
                {
                    actions.push(Action::OpenSource(path));
                }
            }
            ui.same_line();
            if ui.button(format!("{} Open folder…", icon::FOLDER)) && dialogs {
                if let Some(path) = rfd::FileDialog::new()
                    .set_title("Open a folder of maps")
                    .pick_folder()
                {
                    actions.push(Action::OpenSource(path));
                }
            }
            ui.same_line();
            if ui.button(format!("{} Open package folder…", icon::PACKAGE)) && dialogs {
                if let Some(path) = rfd::FileDialog::new()
                    .set_title("Open a package folder")
                    .pick_folder()
                {
                    actions.push(Action::OpenSource(path));
                }
            }
            ui.separator();
            {
                let _title = ui.push_font(fonts.title);
                ui.text("Levels");
            }
            ui.set_next_item_width(ui.content_region_avail()[0].min(360.0));
            ui.input_text("##home-level-search", &mut st.level_search)
                .hint("Search levels…")
                .build();
            let needle = st.level_search.trim().to_lowercase();
            let mut maps = app.halo2_map_entries();
            maps.extend(app.halo1_map_entries());
            maps.retain(|entry| {
                (entry.group != MapGroup::SharedAndMenu || !needle.is_empty())
                    && (entry.stem.to_lowercase().contains(&needle)
                        || entry.label.to_lowercase().contains(&needle))
            });
            if maps.is_empty() {
                let message = if needle.is_empty() {
                    "Open a disc or folder to find levels"
                } else {
                    "No levels match your search"
                };
                theme::empty_card(ui, fonts, message, || {});
            } else {
                let columns = (ui.content_region_avail()[0] / 210.0).floor().clamp(1.0, 4.0);
                for entries in maps.chunk_by(|a, b| a.group == b.group && a.halo1 == b.halo1) {
                    let group = entries[0].group;
                    let halo1 = entries[0].halo1;
                    let title = if halo1 {
                        format!("Halo 1 · {}", group.label())
                    } else {
                        group.label().to_owned()
                    };
                    theme::section(ui, title);
                    if let Some(_grid) = ui.begin_table(
                        format!("##home-levels-{halo1}-{}", group.key()),
                        columns as usize,
                    ) {
                        for entry in entries {
                            ui.table_next_column();
                            if ui.selectable(format!("{}##home-level-{}", entry.label, entry.stem)) {
                                actions.push(if halo1 {
                                    Action::SelectHalo1Map(entry.stem.to_owned())
                                } else {
                                    Action::SelectMap(entry.stem.to_owned())
                                });
                            }
                            ui.set_item_tooltip(entry.stem);
                        }
                    }
                }
            }
            ui.separator();
            {
                let _title = ui.push_font(fonts.title);
                ui.text("Project packages");
            }
            let packages = app.packages();
            if packages.is_empty() {
                ui.text_disabled("No authored packages yet.");
            } else {
                for package in packages {
                    let caption = package
                        .description
                        .as_deref()
                        .map_or_else(|| package.map.clone(), |d| format!("{} · {d}", package.map));
                    if ui.selectable(format!(
                        "{}  {}##home-package-{}",
                        icon::PACKAGE,
                        package.name,
                        package.dir
                    )) {
                        actions.push(Action::OpenPackageEntry(package.dir.clone()));
                    }
                    ui.same_line();
                    ui.text_disabled(caption);
                }
            }
            ui.separator();
            super::workspace::start_page(ui, app, extraction, fonts, dialogs);
        },
    );
}
