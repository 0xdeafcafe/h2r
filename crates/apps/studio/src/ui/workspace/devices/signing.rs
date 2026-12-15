//! Only public identities enter the UI. Xcode and the Xbox packaging tools
//! read key material when the operator actually starts the recipe.
use super::*;
use crate::device_build::signing::{self, Inventory};
use std::sync::mpsc;

#[derive(Default)]
pub(super) struct Signing {
    teams: Inventory,
    pending: Option<mpsc::Receiver<Inventory>>,
    requested: bool,
    selected: [String; 2],
    manual: [bool; 2],
    pub(super) xbox_folder: String,
}

impl Signing {
    fn refresh(&mut self, root: PathBuf) {
        if self.pending.is_some() {
            return;
        }
        self.requested = true;
        let (tx, rx) = mpsc::channel();
        self.pending = Some(rx);
        std::thread::spawn(move || {
            let _ = tx.send(signing::discover(&root));
        });
    }

    pub(super) fn team(&self, target: Target) -> String {
        if target.apple() {
            self.selected[usize::from(target == Target::Tvos)]
                .trim()
                .to_string()
        } else {
            String::new()
        }
    }

    pub(super) fn problem(&self, target: Target, action: Action) -> Option<&str> {
        if !target.apple() || !matches!(action, Action::Build | Action::Install) {
            return None;
        }
        let slot = usize::from(target == Target::Tvos);
        if self.manual[slot] && self.selected[slot].trim().is_empty() {
            return Some("Enter your 10-character development team ID.");
        }
        None
    }

    /// How `action` on `target` is signed, in a few words: the line a step
    /// shows where the signing controls are drawn under another step.
    pub(super) fn summary(&self, target: Target, action: Action) -> String {
        if target == Target::Xbox {
            return match self.xbox_folder.trim() {
                "" => "Default development signing folder".into(),
                dir => format!("Signing folder {dir}"),
            };
        }
        if !target.apple() {
            return "This Mac's Android debug key".into();
        }
        let slot = usize::from(target == Target::Tvos);
        let picked = self.selected[slot].trim();
        if !picked.is_empty() {
            return match self.teams.teams.iter().find(|t| t.id == picked) {
                Some(team) => format!("{} · {}", team.name, team.id),
                None => format!("Team {picked}"),
            };
        }
        if self.manual[slot] {
            return "Team ID not entered".into();
        }
        let configured = if slot == 0 { &self.teams.ios_team } else { &self.teams.tvos_team };
        match (action, configured) {
            (Action::Build, _) => "Unsigned build".into(),
            (_, Some(team)) => format!("Project team · {team}"),
            _ => "Project team".into(),
        }
    }

    pub(super) fn show(
        &mut self,
        ui: &Ui,
        target: Target,
        action: Action,
        dialogs: bool,
        root: Option<&PathBuf>,
    ) {
        if target == Target::Xbox {
            theme::group_header(ui, "Xbox signing");
            if dialogs && controls::picker(ui, "Key folder", "device-keys-browse") {
                if let Some(path) = rfd::FileDialog::new()
                    .set_title("Xbox development signing folder")
                    .pick_folder()
                {
                    self.xbox_folder = path.display().to_string();
                }
            }
            if dialogs {
                controls::same_line_with_room(ui, 180.);
            }
            ui.set_next_item_width(ui.content_region_avail()[0]);
            ui.input_text("##device-xbox-keys", &mut self.xbox_folder)
                .hint("Default development signing folder")
                .build();
            controls::note(
                ui,
                "Use your existing signing folder or choose an empty one to create a development certificate. Keep it private.",
                None,
            );
        } else if target.apple() {
            theme::group_header(ui, "Apple signing");
            if dialogs
                && !self.requested
                && let Some(dir) = root
            {
                self.refresh(dir.clone());
            }
            if let Some(rx) = self.pending.as_ref() {
                match rx.try_recv() {
                    Ok(v) => {
                        self.teams = v;
                        self.pending = None;
                    }
                    Err(mpsc::TryRecvError::Disconnected) => {
                        self.teams.note = Some("Could not read signing teams. Try Refresh.".into());
                        self.pending = None;
                    }
                    Err(mpsc::TryRecvError::Empty) => {}
                }
            }
            let slot = usize::from(target == Target::Tvos);
            let configured = if slot == 0 {
                &self.teams.ios_team
            } else {
                &self.teams.tvos_team
            };
            let default = if action == Action::Build {
                "Unsigned build".into()
            } else {
                configured
                    .as_ref()
                    .map(|t| format!("Use project team · {t}"))
                    .unwrap_or("Use project team".into())
            };
            let manual = &mut self.manual[slot];
            let selected = &mut self.selected[slot];
            let mut items = vec![(String::new(), default)];
            for team in &self.teams.teams {
                items.push((team.id.clone(), format!("{} · {}", team.name, team.id)));
            }
            if let Some(id) = configured
                && !items.iter().any(|(t, _)| t == id)
            {
                items.push((id.clone(), format!("Project team · {id}")));
            }
            let custom = "Enter team ID…";
            let caption = if *manual {
                custom
            } else {
                items
                    .iter()
                    .find(|(id, _)| id == selected)
                    .map_or(selected.as_str(), |(_, label)| label.as_str())
            };
            ui.text("Development team");
            let width = ui.content_region_avail()[0];
            if let Some(_combo) =
                theme::combo(ui, "##device-teams", caption, (width - 91.).max(100.))
            {
                for (id, label) in &items {
                    if ui
                        .selectable_config(label)
                        .selected(!*manual && *selected == *id)
                        .build()
                    {
                        *manual = false;
                        selected.clone_from(id);
                    }
                }
                if ui.selectable_config(custom).selected(*manual).build() {
                    *manual = true;
                }
            }
            controls::same_line_if_fits(ui, "Refresh");
            let refresh = if self.pending.is_some() {
                controls::readout(ui, "Looking…", None);
                false
            } else {
                controls::action(ui, "Refresh", "device-team-refresh")
            };
            if *manual {
                ui.set_next_item_width(ui.content_region_avail()[0]);
                if ui
                    .input_text("##device-team-id", selected)
                    .hint("Team ID · 10 letters and numbers")
                    .build()
                {
                    selected.make_ascii_uppercase();
                }
            }
            if let Some(note) = &self.teams.note {
                controls::note(ui, note, None);
            } else if !selected.is_empty() {
                controls::note(
                    ui,
                    "Xcode manages signing and provisioning for this team.",
                    None,
                );
            } else if action == Action::Install && configured.is_none() && self.pending.is_none() {
                controls::note(
                    ui,
                    "Choose a development team or configure one in Xcode before installing.",
                    Some(theme::WARN),
                );
            }
            if refresh
                && dialogs
                && let Some(dir) = root
            {
                self.refresh(dir.clone());
            }
        } else {
            theme::group_header(ui, "Android signing");
            controls::note(
                ui,
                "The Android SDK signs the APK with this Mac’s debug key. Use the same Mac for updates.",
                None,
            );
        }
    }
}
