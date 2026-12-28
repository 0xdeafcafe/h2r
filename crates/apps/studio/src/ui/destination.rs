//! A local destination for one draft. Choosing a package here must never
//! apply the edits waiting for the workspace's edit-target picker.
use crate::app::{App, edit_target::slug_of, new_asset::PackageDraft, package_doc};
use crate::app::patch_store::{SCRATCH, SCRATCH_LABEL};
use crate::ui::kit::{dialog::{Body, Choice, Dialog}, field::TextField, icon::Icon, layout, tips::Tip};
use dear_imgui_rs::Ui;

use super::package_dialogs::package_name_issue;

type Local = (String, String);

impl PackageDraft {
    pub(in crate::ui) fn blocked(&self, selected: &str) -> Option<&'static str> {
        if self.creating && !selected.is_empty() {
            Some("Create the package or go back to the current one")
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

    /// Tag files need an existing local package. Level edits and Bring
    /// also offer Unsorted, which is created only on the first write.
    pub(in crate::ui) fn draw(&mut self, ui: &Ui, app: &App, d: &Body<'_>, selected: &mut String) -> bool {
        self.field(ui, app, d, selected, false)
    }

    pub(in crate::ui) fn draw_for_edits(&mut self, ui: &Ui, app: &App, d: &Body<'_>, selected: &mut String) -> bool {
        self.field(ui, app, d, selected, true)
    }

    fn field(&mut self, ui: &Ui, app: &App, d: &Body<'_>, selected: &mut String, edits: bool) -> bool {
        let before = selected.clone();
        let mut locals = app.local_packages();
        if edits && !locals.iter().any(|(id, _)| id == SCRATCH) {
            locals.push((SCRATCH.into(), SCRATCH_LABEL.into()));
        }
        let target = app.edit_target();
        self.sync(selected, &locals, Some(target.as_deref().unwrap_or(SCRATCH)));
        let current = locals.iter().position(|(id, _)| id == selected)
            .map_or(usize::MAX, |index| index + 1);
        let mut options = vec![("", "New package…")];
        options.extend(locals.iter().map(|(id, name)| {
            ("Local packages", if name.is_empty() { id.as_str() } else { name.as_str() })
        }));
        let choice = Choice {
            id: "destination-package", label: "Saves to", icon: Icon::Package,
            tip: if edits { "The package for edits to this level" } else { "The package that will hold this tag" },
        };
        match choice.show(d, &options, current, &mut self.query) {
            Some(0) => {
                self.creating = true;
                self.name = super::package_dialogs::suggested_name(&app.known_packages());
                self.error = None;
            }
            Some(index) => {
                selected.clone_from(&locals[index - 1].0);
                *self = Self::default();
            }
            None => {}
        }
        if let Some(id) = &self.missing {
            d.note(format!("Package {id} is unavailable"));
        }
        if self.creating {
            let mut shown = true;
            Dialog::new("New package###destination-create").show(ui, &mut shown, |nested| {
                let known = app.known_packages();
                nested.body(|| layout::column(ui, |column| {
                    if column.put(|width| {
                        let why = package_name_issue(&self.name, &known);
                        let tip = Tip::new("Name", "The name of the new local package");
                        let field = TextField::new("destination-name", tip, "Package name", width).select_all();
                        nested.input_field("Name", field, &mut self.name, why.as_deref())
                    }) {
                        self.error = None;
                    }
                    if let Some(why) = &self.error {
                        column.put(|_| nested.form("", |_| nested.error(why)));
                    }
                }));
                let off = package_name_issue(&self.name, &known);
                match nested.action("package-create", "Make", false, off.as_deref()) {
                    Some(true) => {
                        self.create(app, selected);
                        !self.creating
                    }
                    hit => hit.is_some(),
                }
            });
            if !shown {
                self.creating = false;
                self.error = None;
            }
        }
        before != *selected
    }
}

#[cfg(all(test, feature = "native"))]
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
        assert!(draft.blocked(&selected).is_none());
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
