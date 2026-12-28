//! Who signs a build: the teams this Mac has, or one that is typed. When
//! there is one team and the project names none, it is taken by itself.
//! Signing keys and developer accounts stay with the platform tools.

use std::path::PathBuf;
use std::sync::mpsc;

use dear_imgui_rs::Ui;

use super::{fact, prop, said};
use crate::device_build::signing::{self, Inventory};
use crate::device_build::{Action, Target};
use crate::ui::file_dialog::FileDialog;
use crate::ui::kit::bar;
use crate::ui::kit::button::{Button, Tone, Tool};
use crate::ui::kit::feedback::{self, Level};
use crate::ui::kit::field::{Combo, TextField};
use crate::ui::kit::form::Property;
use crate::ui::kit::icon::Icon;
use crate::ui::kit::layout::{self, Pad};
use crate::ui::kit::menu::{MenuRow, rule};
use crate::ui::kit::tips::{Bound, Tip};
use crate::ui::kit::tokens::{self as t, size, space};
use crate::ui::kit::words;

#[derive(Default)]
pub(super) struct Signing {
    teams: Inventory,
    pending: Option<mpsc::Receiver<Inventory>>,
    requested: bool,
    selected: [String; 2],
    // Only selected reaches the recipe and the saved device preferences.
    draft: [Option<String>; 2],
    previous: [Vec<String>; 2],
    pub(super) xbox_folder: String,
}

const ID_HINT: &str = "Use exactly 10 letters A to Z or digits 0 to 9.";
const CANCEL_HINT: &str = "Discards the typed ID and leaves the signing choice as it was";
const SETUP_FORM: f32 = 532.0;

fn valid_id(id: &str) -> bool {
    id.len() == 10 && id.bytes().all(|c| c.is_ascii_alphanumeric())
}

fn choose(selected: &mut String, previous: &mut Vec<String>, id: &str) {
    if (!id.is_empty() && !valid_id(id)) || selected.eq_ignore_ascii_case(id) {
        return;
    }
    previous.push(std::mem::replace(selected, id.to_ascii_uppercase()));
}

impl Signing {
    pub(super) fn show_draft(&mut self, target: Target, draft: &str) {
        self.requested = true;
        self.draft[usize::from(target == Target::Tvos)] = Some(draft.to_owned());
    }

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

    /// What is kept for `target`: its team, and the Xbox signing folder.
    pub(super) fn load(&mut self, target: Target, team: &str, xbox_folder: &str) {
        if target.apple() {
            let slot = usize::from(target == Target::Tvos);
            self.selected[slot] = if valid_id(team) { team.to_ascii_uppercase() } else { String::new() };
            self.draft[slot] = None;
            self.previous[slot].clear();
        }
        xbox_folder.clone_into(&mut self.xbox_folder);
    }

    pub(super) fn team_count(&self, target: Target) -> Option<usize> {
        self.draft[usize::from(target == Target::Tvos)].as_ref().map(|s| s.chars().count())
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
        if self.draft[slot].is_some() {
            return Some("Use the team ID or choose a signing team from the list first.");
        }
        None
    }

    /// How `action` on `target` is signed, in a few words: the line a step
    /// shows where the signing controls are drawn under another step.
    pub(super) fn summary(&self, target: Target, action: Action) -> String {
        if target == Target::Xbox {
            return match self.xbox_folder.trim() {
                "" => "The usual development folder".into(),
                dir => format!("The folder {dir}"),
            };
        }
        if !target.apple() {
            return "Android build tools".into();
        }
        let slot = usize::from(target == Target::Tvos);
        let picked = self.selected[slot].trim();
        if !picked.is_empty() {
            return match self.teams.teams.iter().find(|t| t.id == picked) {
                Some(team) => format!("{}, {}", team.name, team.id),
                None => format!("Team {picked}"),
            };
        }
        let configured = if slot == 0 { &self.teams.ios_team } else { &self.teams.tvos_team };
        match (action, configured) {
            (Action::Build, _) => "Unsigned build".into(),
            (_, Some(team)) => format!("The project's team, {team}"),
            _ => "The project's team".into(),
        }
    }

    /// The rows that say who signs a build for `target`, and change it.
    pub(super) fn show(&mut self, ui: &Ui, target: Target, dialogs: bool, root: Option<&PathBuf>) {
        if target == Target::Xbox {
            self.xbox_group(ui, dialogs);
        } else if target.apple() {
            self.apple_group(ui, target, dialogs, root, false, None);
        } else {
            fact(ui, "device-key", "Signing", "Use the same computer to update an installed game", "Android build tools");
        }
    }

    pub(super) fn setup(&mut self, ui: &Ui, target: Target, dialogs: bool, root: Option<&PathBuf>, open_xcode: Option<Button<'_>>) -> bool {
        if target.apple() {
            let _room = crate::ui::kit::pane::window::RightRoom::new(ui, (ui.content_region_avail()[0] - SETUP_FORM).max(0.0));
            self.apple_group(ui, target, dialogs, root, true, open_xcode)
        } else {
            self.show(ui, target, dialogs, root);
            false
        }
    }

    pub(super) fn checks(&mut self, ui: &Ui, dialogs: bool, root: Option<PathBuf>) {
        self.teams_landed();
        let message = if self.pending.is_some() {
            "Looking for teams"
        } else if !self.requested {
            "Read the signing teams for this project"
        } else if self.teams.teams.is_empty() {
            "No team found in Xcode"
        } else {
            "Signing teams found in Xcode"
        };
        let off = if !dialogs || root.is_none() {
            Some("Read teams in the desktop app with the project open")
        } else {
            self.pending.is_some().then_some("Looking for teams")
        };
        let read = layout::column(ui, |column| column.inset(Pad::sides(space::edge(), 0.0), |column| {
            column.gap(space::GROUP);
            column.put(|width| feedback::message(ui, Level::Info, self.teams.note.as_deref().unwrap_or(message), width));
            column.put(|width| words::paragraph(ui, "Add an account in Xcode, then read the teams again. You can also enter a team ID here.", t::DIM, width));
            column.put(|_| Button::new("setup-read-teams", "Read teams again", "Asks Xcode which teams your account is in")
                .icon(Icon::Refresh).off(off).show(ui))
        }));
        if read && let Some(root) = root {
            self.refresh(root);
        }
    }

    fn xbox_group(&mut self, ui: &Ui, dialogs: bool) {
        let does = "The folder of the certificate the console's package is signed with. An empty folder gets a new one";
        let tip = Tip::new("Signing folder", does);
        prop("device-xbox-keys", tip).form(ui, |w, _| {
            let browse = Button::new("device-keys-browse", "Choose…", "Picks the folder").beside_field();
            let browse_w = if dialogs { browse.natural(ui) + space::icon() } else { 0.0 };
            bar::action_group_spaced(ui, space::icon(), |row| {
                row.item(w - browse_w, |ui| TextField::new("device-xbox-keys", tip, "The usual development folder", w - browse_w).show(ui, &mut self.xbox_folder));
                if dialogs {
                    if row.show(browse)
                        && let Some(path) = FileDialog::new().set_title("Xbox development signing folder").pick_folder()
                    {
                        self.xbox_folder = path.display().to_string();
                    }
                }
            });
        });
        said(ui, None, "Use the same folder for every update, and keep it to yourself.");
    }

    /// The worker's list of teams, once it is there.
    fn teams_landed(&mut self) {
        let Some(rx) = self.pending.as_ref() else { return };
        match rx.try_recv() {
            Ok(v) => self.teams = v,
            Err(mpsc::TryRecvError::Disconnected) => {
                self.teams.note = Some("The signing teams could not be read. Read them again.".into());
            }
            Err(mpsc::TryRecvError::Empty) => return,
        }
        self.pending = None;
    }

    fn apple_group(&mut self, ui: &Ui, target: Target, dialogs: bool, root: Option<&PathBuf>, setup: bool, open_xcode: Option<Button<'_>>) -> bool {
        if dialogs
            && !self.requested
            && let Some(dir) = root
        {
            self.refresh(dir.clone());
        }
        self.teams_landed();
        let slot = usize::from(target == Target::Tvos);
        let configured = if slot == 0 { &self.teams.ios_team } else { &self.teams.tvos_team };
        let (draft, selected, previous) = (&mut self.draft[slot], &mut self.selected[slot], &mut self.previous[slot]);
        // One team and nothing else to go by: it is the one.
        if dialogs && selected.is_empty() && previous.is_empty() && draft.is_none() && configured.is_none()
            && let [only] = self.teams.teams.as_slice()
        {
            selected.clone_from(&only.id);
        }
        let none = if configured.is_some() { "The project's own team" } else { "No team, build only" };
        let mut items = vec![(String::new(), none.to_owned())];
        items.extend(self.teams.teams.iter().map(|team| (team.id.clone(), format!("{}, {}", team.name, team.id))));
        if let Some(id) = configured
            && !items.iter().any(|(t, _)| t == id)
        {
            items.push((id.clone(), format!("The project's team, {id}")));
        }
        let shown = match items.iter().find(|(id, _)| id == selected) {
            _ if draft.is_some() => "A team ID typed below".to_owned(),
            Some((_, label)) => label.clone(),
            None => selected.clone(),
        };
        let looking = if !dialogs || root.is_none() {
            Some("Read teams in the desktop app with the project open")
        } else {
            self.pending.is_some().then_some("Looking for teams")
        };
        let mut again = false;
        let does = "The Apple team a build is signed for. With nobody picked, Install uses the project's own team";
        let tip = Tip::new("Signed by", does);
        let open = layout::column(ui, |column| {
            let mut enter = false;
            column.put(|_| signing_row(ui, prop("device-teams", tip), setup, |w| {
                let gap = if setup { space::word() } else { space::icon() };
                let tool_w = if setup { size::TOOL } else { size::field() };
                bar::action_group_spaced(ui, gap, |row| {
                    let width = (w - tool_w - gap).max(1.0);
                    row.item(width, |ui| Combo::new("device-teams", tip, &shown, width).list(ui, || {
                        for (id, label) in &items {
                            let does = if id.is_empty() { "Builds it with no signature. Install then uses the project's team" } else { "Xcode signs it for this team" };
                            if MenuRow::new(&format!("device-team-{id}"), label).does(does).radio(draft.is_none() && *selected == *id).show(ui) {
                                *draft = None;
                                choose(selected, previous, id);
                            }
                        }
                        rule(ui);
                        if MenuRow::new("device-team-typed", "Type a team ID…").does("Opens a field for a team this Mac does not list").radio(draft.is_some()).show(ui) {
                            draft.get_or_insert_with(String::new);
                        }
                        if setup && draft.is_some()
                            && MenuRow::from_label("Cancel###device-cancel-team").does(CANCEL_HINT).show(ui)
                        {
                            *draft = None;
                        }
                    }));
                    let tool = Tool::new("device-team-refresh", Icon::Refresh, "Read the teams again", "Asks Xcode which teams your account is in");
                    again = row.item(tool_w, |ui| tool.side(size::field()).off(looking).show(ui));
                });
            }));
            if let Some(value) = draft.as_mut() {
                let tip = Tip::new("Team ID", "Enter the 10 letters and digits of your developer team ID").key(Bound::Focused("Return"));
                column.put(|_| signing_row(ui, prop("device-team-id", tip), setup, |w| {
                    enter = TextField::new("device-team-id", tip, "Team ID", w).on_return().show(ui, value);
                }));
                let count = value.chars().count();
                let note = if !value.bytes().all(|c| c.is_ascii_alphanumeric()) || count > 10 {
                    ID_HINT
                } else if valid_id(value) {
                    "Xcode checks signing when you install."
                } else {
                    "Use the 10 letters and numbers from your developer account."
                };
                if setup {
                    column.put(|_| crate::ui::kit::form::layout::field_note(ui, note, size::LABEL_W + space::tab(), None));
                } else {
                    column.put(|_| said(ui, None, &format!("{count} of 10 characters. {note}")));
                }
            }
            let valid = draft.as_deref().is_some_and(valid_id);
            let use_team = draft.is_some().then_some(
                Button::new("device-use-team", "Use this team", "Keeps this team ID for the next build and install")
                    .tone(Tone::Primary)
                    .key(Bound::Focused("Return"))
                    .off((!valid).then_some(ID_HINT)),
            );
            let (apply, open, cancel) = if setup {
                let (apply, open) = column.put(|_| setup_actions(ui, use_team, open_xcode));
                (apply, open, false)
            } else if let Some(use_team) = use_team {
                column.put(|_| bar::action_group_spaced(ui, space::word(), |row| {
                    let apply = row.show(use_team);
                    let cancel = row.show(Button::new("device-cancel-team", "Cancel", CANCEL_HINT));
                    (apply, false, cancel)
                }))
            } else {
                (false, false, false)
            };
            if let Some(value) = draft.as_mut() {
                if valid && (enter || apply) {
                    choose(selected, previous, value);
                    *draft = None;
                } else if cancel {
                    *draft = None;
                }
            } else if !previous.is_empty()
                && column.put(|_| Button::new("device-undo-team", "Undo team change", "Restores the previous signing choice").show(ui))
                && let Some(before) = previous.pop()
            {
                *selected = before;
            }
            if !setup && let Some(note) = &self.teams.note {
                column.put(|_| said(ui, None, note));
            } else if !setup && draft.is_none() && selected.is_empty() && configured.is_none() && self.pending.is_none() {
                column.put(|_| said(ui, Some(Level::Warning), if !self.requested {
                    "The teams of this Mac were not read. The desktop app reads them."
                } else if self.teams.teams.is_empty() {
                    "No signing team was found. Add your Apple account in Xcode, under Settings > Accounts, then read the teams again."
                } else {
                    "To install it, pick the team that signs it."
                }));
            }
            open
        });
        if again
            && dialogs
            && let Some(dir) = root
        {
            self.refresh(dir.clone());
        }
        open
    }
}

fn setup_actions(ui: &Ui, use_team: Option<Button<'_>>, open_xcode: Option<Button<'_>>) -> (bool, bool) {
    let note = "Add an account in Settings > Accounts.";
    let pad = Pad { top: size::DIALOG_INSET, ..Pad::sides(space::edge(), space::GROUP) };
    layout::column(ui, |column| column.inset(pad, |column| {
        column.put(|room| {
            let gap = space::icon();
            let height = size::button();
            bar::action_group_spaced(ui, gap, |row| {
                let apply = use_team.is_some_and(|button| row.show(button));
                let Some(open_xcode) = open_xcode else { return (apply, false) };
                let rule = bar::strip_rule_width();
                if use_team.is_some_and(|button| button.natural(ui) + 2.0 * gap + rule + open_xcode.natural(ui) <= room) {
                    row.item(rule, |ui| {
                        let [x, y] = ui.cursor_screen_pos();
                        bar::command_divider_at([x + rule * 0.5, y + height * 0.5]);
                        ui.dummy([rule, height]);
                    });
                }
                let open = row.show(open_xcode);
                let width = ui.calc_text_size(note)[0].ceil().min(room);
                row.item(width, |ui| {
                    let [x, y] = ui.cursor_screen_pos();
                    crate::ui::kit::touch::text(ui, &crate::theme::paint(), x, y, height, width, t::DIM, note);
                    ui.dummy([width, height]);
                });
                (apply, open)
            })
        })
    }))
}

fn signing_row(ui: &Ui, row: Property<'_>, setup: bool, field: impl FnOnce(f32)) {
    if setup {
        row.show(ui, |w, _| field(w));
    } else {
        row.form(ui, |w, _| field(w));
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_a_complete_team_id_is_an_edit() {
        let mut selected = String::new();
        let mut undo = Vec::new();
        for bad in ["ninechars", "abcdefghijk", "123456789!", "123456789é", "123456789 "] {
            choose(&mut selected, &mut undo, bad);
            assert!(selected.is_empty() && undo.is_empty());
        }
        choose(&mut selected, &mut undo, "abcde12345");
        choose(&mut selected, &mut undo, "ABCDE12345");
        assert_eq!(selected, "ABCDE12345");
        assert_eq!(undo, vec![String::new()]);
    }

    #[test]
    fn typing_a_team_leaves_the_recipe_alone_until_use_then_undo_restores_it() {
        use super::super::tests::state;
        use crate::app::device_hub::stand_in;
        use crate::devices::{Board, Kind, Met, Need, SetUp};
        use crate::script::{Button as Mouse, Step};

        let board = || Board {
            set_up: Some(SetUp { kind: Kind::Phone, needs: vec![(Need::Signing, Met::No)], ..SetUp::default() }),
            ..stand_in::board()
        };
        let click = |label: &str| Step::Click(label.into(), Mouse::Left);
        state("signing-draft", board, |h, app, _| {
            h.step(app, &click("###devices-add")).unwrap();
            h.frames(app, 3).unwrap();
            h.step(app, &click("###device-teams")).unwrap();
            h.step(app, &click("###menu-device-team-typed")).unwrap();
            h.frames(app, 2).unwrap();
            h.step(app, &click("##device-team-id")).unwrap();
            h.step(app, &Step::Type("abcde12345".into())).unwrap();
            h.step(app, &Step::Key(dear_imgui_rs::Key::Tab, 1)).unwrap();
            h.frames(app, 2).unwrap();
            assert!(app.devices.sends(Kind::Phone).team.is_empty());
            assert!(h.scene.find("###device-use-team").is_ok());
            h.step(app, &click("###device-use-team")).unwrap();
            h.frames(app, 2).unwrap();
            assert_eq!(app.devices.sends(Kind::Phone).team, "ABCDE12345");
            assert!(h.scene.find("##device-team-id").is_err());
            h.step(app, &click("###device-undo-team")).unwrap();
            h.frames(app, 2).unwrap();
            assert!(app.devices.sends(Kind::Phone).team.is_empty());
            assert!(h.scene.find("###device-undo-team").is_err());
            assert!(h.scene.find("###device-teams").is_ok());
        });
    }

}
