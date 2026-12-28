//! Whose signature a build carries, in Details and in the set-up of Apple's
//! devices. Apple signing shows
//! public identities only. Xcode and the Xbox packaging tools read key
//! material when the operator actually starts the recipe. The Android debug
//! key is the one key this page moves: it shows that key's certificate and
//! copies the file on **Export key** and **Import key**
//! (`device_build::android_key`), for a second Mac that updates an app the
//! first one installed.

use std::path::PathBuf;
use std::sync::mpsc;

use dear_imgui_rs::Ui;
use host_shell::words::say;

use super::{fact, prop, said};
use crate::device_build::android_key::{self, Refusal};
use crate::device_build::signing::{self, Inventory};
use crate::device_build::{Action, Target};
use crate::ui::file_dialog::FileDialog;
use crate::ui::kit::bar;
use crate::ui::kit::button::{Button, Tool};
use crate::ui::kit::feedback::Level;
use crate::ui::kit::field::{Combo, TextField};
use crate::ui::kit::icon::Icon;
use crate::ui::kit::menu::{MenuRow, dialog_foot, rule};
use crate::ui::kit::tips::Tip;
use crate::ui::kit::tokens::{self as t, size, space};
use crate::ui::kit::words::paragraph;

const REPLACE_KEY: &str = "Replace the Android debug key###device-key-replace";
const EXPORTED_NAME: &str = "h2-quest-debug.keystore";
const KEY_FILES: &[&str] = &["keystore"];

#[derive(Default)]
pub(super) struct Signing {
    teams: Inventory,
    pending: Option<mpsc::Receiver<Inventory>>,
    requested: bool,
    selected: [String; 2],
    manual: [bool; 2],
    pub(super) xbox_folder: String,
    android: Android,
}

/// The Android debug key: the last reading, the worker reading, exporting
/// or importing it, an import waiting for the operator's Replace, and what
/// the last copy came to.
#[derive(Default)]
struct Android {
    key: android_key::Key,
    read: bool,
    /// Whether the first reading landed.
    looked: bool,
    worker: Option<mpsc::Receiver<Done>>,
    /// The file picked for import and what it holds, until Replace or Cancel.
    offer: Option<(PathBuf, android_key::Certificate)>,
    /// What the last export or import came to, and how it went.
    result: Option<(String, Level)>,
}

enum Done {
    Read(android_key::Key),
    Exported(PathBuf, Result<android_key::Exported, Refusal>),
    /// The picked file, checked: an import asks before it replaces.
    Checked(PathBuf, Result<android_key::Certificate, Refusal>),
    Imported(Result<android_key::Imported, Refusal>),
}

impl Signing {
    /// The Android key worker's answer, whichever step is open.
    pub(super) fn tick(&mut self) {
        let Some(rx) = self.android.worker.as_ref() else {
            return;
        };
        let done = match rx.try_recv() {
            Ok(done) => Some(done),
            Err(mpsc::TryRecvError::Disconnected) => {
                self.android.result = Some((android_key::Refusal::Tool.words(), Level::Warning));
                None
            }
            Err(mpsc::TryRecvError::Empty) => return,
        };
        self.android.worker = None;
        if let Some(done) = done {
            self.android_landed(done);
        }
    }

    /// One worker at a time reads, exports or imports the key: openssl
    /// and the file copies never hold the window.
    fn android_work(&mut self, work: impl FnOnce() -> Done + Send + 'static) {
        let (tx, rx) = mpsc::channel();
        self.android.worker = Some(rx);
        std::thread::spawn(move || {
            let _ = tx.send(work());
        });
    }

    fn android_landed(&mut self, done: Done) {
        let android = &mut self.android;
        match done {
            Done::Read(key) => {
                android.key = key;
                android.looked = true;
            }
            Done::Exported(to, Ok(exported)) => {
                android.result = Some((
                    format!(
                        "Exported to {}. SHA-256 {}.",
                        to.display(),
                        exported.certificate.groups()
                    ),
                    Level::Done,
                ));
            }
            Done::Exported(_, Err(why)) => android.result = Some((why.words(), Level::Warning)),
            Done::Checked(from, Ok(certificate)) => {
                if matches!(&android.key.state, android_key::State::Present(here) if *here == certificate)
                {
                    android.result =
                        Some(("That is already this Mac's debug key.".into(), Level::Done));
                } else {
                    android.offer = Some((from, certificate));
                }
            }
            Done::Checked(_, Err(why)) => android.result = Some((why.words(), Level::Warning)),
            Done::Imported(Ok(imported)) => {
                let words = match &imported.backup {
                    Some(backup) => format!(
                        "Imported key {}. The previous one is kept beside it as {}.",
                        imported.certificate.groups(),
                        backup.file_name().map_or_else(
                            || backup.display().to_string(),
                            |n| n.to_string_lossy().into_owned()
                        )
                    ),
                    None => format!("Imported key {}.", imported.certificate.groups()),
                };
                android.key = android_key::Key {
                    path: android_key::path(),
                    state: android_key::State::Present(imported.certificate),
                };
                android.result = Some((words, Level::Done));
            }
            Done::Imported(Err(why)) => android.result = Some((why.words(), Level::Warning)),
        }
    }

    /// The question before a key the operator picked replaces this Mac's. A
    /// modal: it blocks until Replace or Cancel.
    pub(super) fn android_dialog(&mut self, ui: &Ui) {
        let Some((from, certificate)) = self.android.offer.clone() else {
            return;
        };
        let here = match &self.android.key.state {
            android_key::State::Present(here) => {
                format!("This Mac's key {} is kept beside it as a backup.", here.groups())
            }
            android_key::State::Unusable(_) => "The file there now is kept beside it as a backup.".to_owned(),
            android_key::State::Missing => "This Mac has no debug key yet.".to_owned(),
        };
        let mut want = true;
        crate::ui::kit::dialog::dialog(ui, REPLACE_KEY, &mut want, [380.0, 150.0], [560.0, 330.0], || {
            let width = ui.content_region_avail()[0];
            let asks = format!(
                "Make {} this Mac's Android debug key? The Quest apps built here are then signed with it, \
                 so they update an app it installed. {here}",
                certificate.groups()
            );
            paragraph(ui, &asks, t::TEXT, width);
            let others = "Other Android debug apps from this Mac need installing again.";
            paragraph(ui, others, t::DIM, width);
            ui.dummy([0.0, space::EDGE]);
            let foot = dialog_foot(ui, "device-key-replace", "Replace key", true, None);
            if foot == Some(true) {
                self.android_work(move || Done::Imported(android_key::import(&from, &android_key::path())));
            }
            foot.is_some()
        });
        if !want {
            self.android.offer = None;
        }
    }

    /// The key, and while the first reading is out or the file cannot sign,
    /// what to do about it.
    fn android_words(&self) -> (String, Option<(String, Option<Level>)>) {
        if !self.android.looked {
            return ("Being read".to_owned(), None);
        }
        match &self.android.key.state {
            android_key::State::Present(certificate) => (certificate.groups(), None),
            android_key::State::Missing => {
                ("None on this Mac yet".to_owned(), Some(("Setup or the first build makes the key.".to_owned(), None)))
            }
            android_key::State::Unusable(why) => {
                let words = format!("{why} Move the file aside, then run Setup, or import a key.");
                ("It can't be read".to_owned(), Some((words, Some(Level::Warning))))
            }
        }
    }

    /// Android signing: the key, what it is for, and the two commands that
    /// move it between Macs.
    fn android_group(&mut self, ui: &Ui, dialogs: bool) {
        if dialogs && !self.android.read {
            self.android.read = true;
            self.android_work(|| Done::Read(android_key::key()));
        }
        let busy = self.android.worker.is_some();
        let (key, trouble) = self.android_words();
        fact(ui, "device-key", "Debug key", "The start of the SHA-256 of the key this Mac signs Quest apps with", &say(&key));
        if let Some((words, level)) = trouble {
            said(ui, level, &words);
        }
        let working = busy.then_some("It is working on the key");
        let missing = (!matches!(self.android.key.state, android_key::State::Present(_))).then_some("There is no debug key to export");
        let (mut export, mut import) = (false, false);
        prop("device-key-move", Tip::new("Another Mac", "Moves the key, so that Mac can update an app this one installed")).form(ui, |_, _| {
            bar::action_group_spaced(ui, space::word(), |row| {
                let does = "Copies the key to a file you choose. Keep the file to yourself: whoever has it can update your apps";
                export = row.show(Button::new("device-key-export", "Export key…", does).icon(Icon::Upload).off(working.or(missing)));
                let does = "Reads a key another Mac exported, and asks before it takes the place of this one";
                import = row.show(Button::new("device-key-import", "Import key…", does).icon(Icon::Download).off(working));
            });
        });
        said(ui, None, "A headset keeps the game's saves only for updates signed with the key that installed it.");
        if let Some((words, level)) = &self.android.result {
            said(ui, Some(*level), words);
        }
        if export && dialogs {
            let key = self.android.key.path.clone();
            let picked = FileDialog::new().set_file_name(EXPORTED_NAME).add_filter("Android debug keystore", KEY_FILES).save_file();
            if let Some(to) = picked {
                self.android_work(move || Done::Exported(to.clone(), android_key::export(&key, &to)));
            }
        }
        if import
            && dialogs
            && let Some(from) = FileDialog::new().add_filter("Android debug keystore", KEY_FILES).pick_file()
        {
            self.android_work(move || Done::Checked(from.clone(), android_key::read(&from)));
        }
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
            team.clone_into(&mut self.selected[slot]);
            self.manual[slot] = false;
        }
        xbox_folder.clone_into(&mut self.xbox_folder);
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
                "" => "The usual development folder".into(),
                dir => format!("The folder {dir}"),
            };
        }
        if !target.apple() {
            return match &self.android.key.state {
                android_key::State::Present(certificate) => {
                    format!("Android debug key {}", certificate.groups())
                }
                _ => "This Mac's Android debug key".into(),
            };
        }
        let slot = usize::from(target == Target::Tvos);
        let picked = self.selected[slot].trim();
        if !picked.is_empty() {
            return match self.teams.teams.iter().find(|t| t.id == picked) {
                Some(team) => format!("{}, {}", team.name, team.id),
                None => format!("Team {picked}"),
            };
        }
        if self.manual[slot] {
            return "Team ID not entered".into();
        }
        let configured = if slot == 0 { &self.teams.ios_team } else { &self.teams.tvos_team };
        match (action, configured) {
            (Action::Build, _) => "Nobody: an unsigned build".into(),
            (_, Some(team)) => format!("The project's team, {team}"),
            _ => "The project's team".into(),
        }
    }

    /// The rows that say who signs a build for `target`, and change it.
    pub(super) fn show(&mut self, ui: &Ui, target: Target, dialogs: bool, root: Option<&PathBuf>) {
        if target == Target::Xbox {
            self.xbox_group(ui, dialogs);
        } else if target.apple() {
            self.apple_group(ui, target, dialogs, root);
        } else {
            self.android_group(ui, dialogs);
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

    fn apple_group(&mut self, ui: &Ui, target: Target, dialogs: bool, root: Option<&PathBuf>) {
        if dialogs
            && !self.requested
            && let Some(dir) = root
        {
            self.refresh(dir.clone());
        }
        self.teams_landed();
        let slot = usize::from(target == Target::Tvos);
        let configured = if slot == 0 { &self.teams.ios_team } else { &self.teams.tvos_team };
        let (manual, selected) = (&mut self.manual[slot], &mut self.selected[slot]);
        let mut items = vec![(String::new(), "Nobody: an unsigned build".to_owned())];
        items.extend(self.teams.teams.iter().map(|team| (team.id.clone(), format!("{}, {}", team.name, team.id))));
        if let Some(id) = configured
            && !items.iter().any(|(t, _)| t == id)
        {
            items.push((id.clone(), format!("The project's team, {id}")));
        }
        let shown = match items.iter().find(|(id, _)| id == selected) {
            _ if *manual => "A team ID typed below".to_owned(),
            Some((_, label)) => label.clone(),
            None => selected.clone(),
        };
        let looking = self.pending.is_some().then_some("It is looking for teams");
        let mut again = false;
        let does = "The Apple team a build is signed for. With nobody picked, Install uses the project's own team";
        let tip = Tip::new("Signed by", does);
        prop("device-teams", tip).form(ui, |w, _| {
            bar::action_group_spaced(ui, space::icon(), |row| {
                let width = w - size::field() - space::icon();
                row.item(width, |ui| Combo::new("device-teams", tip, &shown, width).list(ui, || {
                    for (id, label) in &items {
                        let does = if id.is_empty() { "Builds it with no signature. Install then uses the project's team" } else { "Xcode signs it for this team" };
                        if MenuRow::new(&format!("device-team-{id}"), label).does(does).radio(!*manual && *selected == *id).show(ui) {
                            *manual = false;
                            selected.clone_from(id);
                        }
                    }
                    rule(ui);
                    if MenuRow::new("device-team-typed", "Type a team ID…").does("Opens a field for a team this Mac does not list").radio(*manual).show(ui) {
                        *manual = true;
                    }
                }));
                let tool = Tool::new("device-team-refresh", Icon::Refresh, "Read the teams again", "Looks in this Mac's keychain and the Xcode projects");
                again = row.item(size::field(), |ui| tool.side(size::field()).off(looking).show(ui));
            });
        });
        if *manual {
            let tip = Tip::new("Team ID", "The team's own ID, from its Apple developer account").note("10 letters and numbers");
            prop("device-team-id", tip).form(ui, |w, _| {
                if TextField::new("device-team-id", tip, "ABCDE12345", w).show(ui, selected) {
                    selected.make_ascii_uppercase();
                }
            });
        }
        if let Some(note) = &self.teams.note {
            said(ui, None, note);
        } else if selected.is_empty() && configured.is_none() && self.pending.is_none() {
            said(ui, Some(Level::Warning), "Install needs a team. Pick one here, or set one in the Xcode project.");
        }
        if again
            && dialogs
            && let Some(dir) = root
        {
            self.refresh(dir.clone());
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn certificate(hex: u8) -> android_key::Certificate {
        android_key::Certificate {
            fingerprint: String::from_utf8(vec![hex; 64]).unwrap(),
            from: "2026-01-01".into(),
            until: "2056-01-01".into(),
        }
    }

    /// What the last export or import came to.
    fn said(signing: &Signing) -> Option<(String, Level)> {
        signing.android.result.clone()
    }

    /// A picked key that is not this Mac's asks before it replaces it. The
    /// key that is already there, a refused file and a finished copy each
    /// say what happened.
    #[test]
    fn an_imported_key_asks_before_it_replaces_this_macs() {
        let (a, b) = (certificate(b'a'), certificate(b'b'));
        let key = PathBuf::from("/home/me/.android/debug.keystore");
        let groups = "BBBB BBBB BBBB BBBB";
        let mut signing = Signing::default();
        let read = android_key::Key {
            path: key.clone(),
            state: android_key::State::Present(a.clone()),
        };
        signing.android_landed(Done::Read(read));
        // The key that is already there needs no Replace.
        let same = PathBuf::from("/out/a.keystore");
        signing.android_landed(Done::Checked(same, Ok(a.clone())));
        assert!(signing.android.offer.is_none());
        let words = "That is already this Mac's debug key.".to_owned();
        assert_eq!(said(&signing), Some((words, Level::Done)));
        // Another Mac's key waits for Replace.
        signing.android.result = None;
        let picked = PathBuf::from("/out/b.keystore");
        signing.android_landed(Done::Checked(picked.clone(), Ok(b.clone())));
        assert_eq!(signing.android.offer, Some((picked, b.clone())));
        assert_eq!(said(&signing), None);
        // Replace said: the import names the key and the backup.
        let imported = android_key::Imported {
            certificate: b.clone(),
            replaced: Some(android_key::State::Present(a)),
            backup: Some(key.with_file_name("debug.keystore.backup")),
        };
        signing.android_landed(Done::Imported(Ok(imported)));
        let present = android_key::State::Present(b.clone());
        assert_eq!(signing.android.key.state, present);
        assert_eq!(signing.android.key.path, android_key::path());
        let words = format!(
            "Imported key {groups}. The previous one is kept beside it as debug.keystore.backup."
        );
        assert_eq!(said(&signing), Some((words, Level::Done)));
        let line = signing.summary(Target::Quest, Action::Install);
        assert!(line.ends_with(groups), "{line}");
        // An export names the file and the key.
        let to = PathBuf::from("/out/quest-debug.keystore");
        let exported = android_key::Exported {
            certificate: b,
            path: to.clone(),
        };
        signing.android_landed(Done::Exported(to.clone(), Ok(exported)));
        let words = format!("Exported to {}. SHA-256 {groups}.", to.display());
        assert_eq!(said(&signing), Some((words, Level::Done)));
        // A file that is no key is refused, in words, without a question.
        let notes = PathBuf::from("/out/notes.txt");
        signing.android_landed(Done::Checked(notes, Err(Refusal::NotADebugKey)));
        let (words, level) = said(&signing).unwrap();
        assert_eq!(level, Level::Warning);
        assert!(words.starts_with("That file is not an Android debug keystore"));
    }

    /// Until the key is read, and when its file cannot sign, the page says
    /// so instead of showing a key.
    #[test]
    fn the_key_line_waits_for_the_reading_and_names_a_broken_file() {
        let mut signing = Signing::default();
        assert_eq!(
            signing.android_words(),
            ("Being read".to_owned(), None)
        );
        signing.android.looked = true;
        let (key, trouble) = signing.android_words();
        assert_eq!(key, "None on this Mac yet");
        let words = "Setup or the first build makes the key.".to_owned();
        assert_eq!(trouble, Some((words, None)));
        let broken = "That file is not a keystore.".to_owned();
        signing.android.key.state = android_key::State::Unusable(broken.clone());
        let (key, trouble) = signing.android_words();
        assert_eq!(key, "It can't be read");
        let words = format!("{broken} Move the file aside, then run Setup, or import a key.");
        assert_eq!(trouble, Some((words, Some(Level::Warning))));
    }
}
