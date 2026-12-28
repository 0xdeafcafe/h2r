//! A local destination for one draft. Choosing a package here must never
//! apply the edits waiting for the workspace's edit-target picker.
use crate::app::{App, edit_target::slug_of, new_asset::PackageDraft, package_doc};
use crate::theme;
use crate::ui::kit::tips;
use dear_imgui_rs::{ChildFlags, StyleVar, Ui, WindowFlags};

type Local = (String, String);

impl PackageDraft {
    pub(in crate::ui) fn blocked(&self, selected: &str) -> Option<&'static str> {
        if self.creating && !selected.is_empty() {
            Some("Create the package or go back to the current one")
        } else if self.choosing {
            Some("Finish choosing a package")
        } else if selected.is_empty() {
            Some("Choose or create a local package")
        } else {
            None
        }
    }

    // A removed package must never redirect Keep to an unrelated package,
    // even if the workspace has a different active target.
    fn sync(&mut self, selected: &mut String, locals: &[Local], target: Option<&str>) {
        let local = |key: &str| locals.iter().any(|(id, _)| id == key);
        if !selected.is_empty() {
            self.missing = (!local(selected)).then(|| std::mem::take(selected));
        } else if let Some(id) = self.missing.as_deref().or(target).filter(|id| local(id)) {
            *selected = id.to_owned();
            self.missing = None;
        }
    }

    fn create(&mut self, app: &App, selected: &mut String) {
        let name = self.name.trim();
        if name.is_empty() {
            return;
        }
        let id = slug_of(name);
        match package_doc::new(&app.data_root(), &id, name) {
            Ok(_) => {
                app.packages_changed();
                *selected = id;
                *self = Self::default();
            }
            Err(e) => self.error = Some(e.to_string()),
        }
    }

    pub(in crate::ui) fn draw(&mut self, ui: &Ui, app: &App, width: f32, selected: &mut String) {
        let locals = app.local_packages();
        self.sync(selected, &locals, app.edit_target().as_deref());
        crate::ui::kit::words::section(ui, "Destination");
        let _pad = ui.push_style_var(StyleVar::WindowPadding(crate::ui::kit::tokens::density::space().window_padding));
        let flags = ChildFlags::BORDERS
            | ChildFlags::AUTO_RESIZE_Y
            | ChildFlags::ALWAYS_AUTO_RESIZE
            | ChildFlags::ALWAYS_USE_WINDOW_PADDING;
        crate::ui::kit::pane::window::placed(
            ui,
            "##asset-destination",
            ui.cursor_screen_pos(),
            [width, 0.0],
            WindowFlags::empty(),
            flags,
            || {
                if let Some(id) = &self.missing {
                    crate::ui::kit::words::note(
                        ui,
                        &format!("Package “{id}” is unavailable."),
                        Some(theme::WARN),
                    );
                }
                if locals.is_empty() || self.creating {
                    self.new_package(ui, app, selected, &locals);
                } else if self.choosing || selected.is_empty() {
                    self.choose(ui, selected, &locals);
                } else if let Some((id, name)) =
                    locals.iter().find(|(id, _)| id == selected.as_str())
                {
                    crate::ui::kit::words::note(ui, &label(id, name), Some(theme::TEXT));
                    crate::ui::kit::bar::action_group(ui, |row| {
                        if locals.len() > 1
                            && tips::told(row.ui(), row.action_off("Change package", "package-change", None), "Chooses another package on this Mac to save into")
                        {
                            self.choosing = true;
                            self.query.clear();
                        }
                        if tips::told(row.ui(), row.ghost("New package", "package-new"), "Makes an empty package to save into") {
                            self.creating = true;
                        }
                    });
                }
            },
        );
    }

    fn choose(&mut self, ui: &Ui, selected: &mut String, locals: &[Local]) {
        let width = ui.content_region_avail()[0].max(1.0);
        if locals.len() > 5 || !self.query.is_empty() {
            crate::ui::kit::field::Search::new("destination-search", "Search local packages", width).show(ui, &mut self.query, &mut false).0;
        } else {
            crate::ui::kit::words::readout(ui, "Choose a local package", None);
        }
        let query = self.query.trim().to_lowercase();
        let rows: Vec<_> = locals
            .iter()
            .filter(|(id, name)| id.contains(&query) || name.to_lowercase().contains(&query))
            .collect();
        if rows.is_empty() {
            crate::ui::kit::words::note(ui, "No matching packages", None);
        } else {
            crate::ui::kit::pane::window::bounded(
                ui,
                "##destinations",
                width,
                crate::ui::kit::tokens::density::row_h(),
                rows.len(),
                5,
                || {
                    for (id, name) in rows {
                        let text = label(id, name);
                        let fit = crate::ui::kit::overlay::fit_text(ui, &text, ui.content_region_avail()[0]);
                        if crate::ui::kit::row::ListRow::new(
                            &format!("{fit}###package-{id}"),
                            id == selected.as_str(),
                        )
                        .keep_open()
                        .draw(ui)
                        {
                            selected.clone_from(id);
                            *self = Self::default();
                        }
                        if fit != text {
                            tips::says(ui, &text);
                        }
                    }
                },
            );
        }
        crate::ui::kit::bar::action_group(ui, |row| {
            if tips::told(row.ui(), row.action_off("New package", "package-new", None), "Makes an empty package to save into") {
                self.creating = true;
            }
            if !selected.is_empty() && tips::told(row.ui(), row.ghost("Back", "package-back"), "Goes back to the package chosen before") {
                self.choosing = false;
            }
        });
    }

    fn new_package(&mut self, ui: &Ui, app: &App, selected: &mut String, locals: &[Local]) {
        crate::ui::kit::words::readout(ui, "New local package", None);
        if crate::ui::kit::field::TextField::new("destination-name", crate::ui::kit::tips::Tip::new("Package", "Its name, and the name of its folder in the repository"), "Package name", ui.content_region_avail()[0].max(1.0)).show(ui, &mut self.name)
        {
            self.error = None;
            self.creating = true;
        }
        let id = slug_of(&self.name);
        let off = if self.name.trim().is_empty() {
            Some("Enter a package name")
        } else if locals.iter().any(|(key, _)| key == &id) {
            crate::ui::kit::words::note(
                ui,
                &format!("“{id}” already exists. Choose it or change the name."),
                Some(theme::WARN),
            );
            Some("This package already exists")
        } else {
            crate::ui::kit::words::note(ui, &format!("packages/{id}"), None);
            None
        };
        if let Some(error) = &self.error {
            crate::ui::kit::words::note(ui, error, Some(theme::ERROR));
        }
        crate::ui::kit::bar::action_group(ui, |row| {
            if tips::told(row.ui(), row.action_off("Create package", "package-create", off), "Makes the package and saves into it from here on") {
                self.create(app, selected);
            }
            if !locals.is_empty() && tips::told(row.ui(), row.ghost("Back", "package-back"), "Goes back to the packages without making one") {
                self.creating = false;
                self.error = None;
            }
        });
    }
}

fn label(id: &str, name: &str) -> String {
    if name.is_empty() || name == id {
        id.to_owned()
    } else {
        format!("{name} · {id}")
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::app::assets::{CreateAsset, NewTagScope};
    use crate::play::testing::Temp;

    #[test]
    fn a_draft_never_silently_switches_packages() {
        let locals = vec![
            ("other".into(), "Other".into()),
            ("mine".into(), "Mine".into()),
        ];
        let mut draft = PackageDraft::default();
        let mut selected = String::new();
        draft.sync(&mut selected, &locals, None);
        assert!(draft.blocked(&selected).is_some());
        draft.sync(&mut selected, &locals, Some("mine"));
        assert_eq!(selected, "mine");
        draft.sync(&mut selected, &locals, Some("other"));
        assert_eq!(selected, "mine");
        for _ in 0..2 {
            draft.sync(&mut selected, &locals[..1], Some("other"));
            assert!(selected.is_empty());
            assert_eq!(draft.missing.as_deref(), Some("mine"));
            assert!(draft.blocked(&selected).is_some());
        }
        draft.sync(&mut selected, &locals, Some("other"));
        assert_eq!(selected, "mine");
        draft.choosing = true;
        assert!(draft.blocked(&selected).is_some());
    }

    #[test]
    fn creating_a_destination_preserves_the_draft_and_only_creates_an_empty_package() {
        let temp = Temp::new("draft-package");
        let data = temp.0.join("data");
        let mut app = App::new();
        app.set_data_root(data.clone());
        crate::ui::new_tag::open(&mut app, NewTagScope::Map("alpha".into()));
        let mut tag = app.edits.new_tag.take().unwrap();
        tag.path = "levels/alpha/sky_light".into();
        tag.destination.creating = true;
        app.edits.picker = Some(Default::default());
        assert!(app.local_packages().is_empty());
        tag.destination.name = "  ".into();
        tag.destination.create(&app, &mut tag.package);
        assert!(!data.join("packages/my-edits").exists());
        tag.destination.name = "Sky tests".into();
        assert!(tag.destination.blocked(&tag.package).is_some());
        tag.destination.create(&app, &mut tag.package);
        assert_eq!(tag.package, "sky-tests");
        assert!(tag.destination.blocked(&tag.package).is_none());
        assert!(
            app.local_packages()
                .iter()
                .any(|(id, _)| id == &tag.package)
        );
        let dir = data.join("packages/sky-tests");
        let loaded = ::workspace::Loaded::from_dir(&dir).unwrap();
        assert!(loaded.package.manifest.items.is_empty());
        assert!(app.edit_target().is_none());
        assert!(app.edits.picker.is_some());
        assert!(app.front_doc().is_none());
        assert_eq!(tag.path, "levels/alpha/sky_light");
        assert_eq!(tag.scope, NewTagScope::Map("alpha".into()));
        assert_eq!(tag.group, map::FourCC(*b"ligh"));

        // Another writer may create the package between drawing and clicking.
        tag.destination.creating = true;
        tag.destination.name = "Sky tests".into();
        tag.destination.create(&app, &mut tag.package);
        assert_eq!(tag.destination.name, "Sky tests");
        assert!(tag.destination.error.is_some());
        assert!(tag.destination.blocked(&tag.package).is_some());
        assert_eq!(tag.package, "sky-tests");

        // Only the separate owner action adds the tag, even if the workspace
        // points elsewhere.
        package_doc::new(&data, "elsewhere", "Elsewhere").unwrap();
        package_doc::edit_target(&data, Some("elsewhere"), false).unwrap();
        app.packages_changed();
        tag.destination.creating = false;
        let request = CreateAsset::Tag {
            group: tag.group,
            path: tag.path,
            maps: tag.scope.maps(),
        };
        assert!(app.create_asset(request, &tag.package).is_ok());
        let loaded = ::workspace::Loaded::from_dir(&dir).unwrap();
        assert_eq!(loaded.package.manifest.items.len(), 1);
        assert_eq!(loaded.package.manifest.items[0].maps, tag.scope.maps());
        assert_eq!(app.edit_target().as_deref(), Some("elsewhere"));
        assert!(app.edits.picker.is_some());
    }
}
